use super::*;
use crate::knowledge::Record;
use std::borrow::Cow;

pub(crate) struct Field<'a, N = &'static str> {
    pub name: N,
    pub text: Cow<'a, str>,
    weight: i64,
}

impl<'a, N> Field<'a, N> {
    pub(crate) fn new(name: N, text: impl Into<Cow<'a, str>>, weight: i64) -> Self {
        Self {
            name,
            text: text.into(),
            weight,
        }
    }
}

fn terms(text: &str) -> BTreeSet<String> {
    let mut items = BTreeSet::new();
    for token in text.split_whitespace() {
        for word in words(token).chain(std::iter::once(token)) {
            if word.len() <= 256 {
                items.insert(word.to_owned());
                let s = stem(word);
                if !s.is_empty() {
                    items.insert(s);
                }
            }
        }
    }
    items
}

fn weights<'a, N>(fields: impl IntoIterator<Item = Field<'a, N>>) -> BTreeMap<String, i64> {
    let mut weights = BTreeMap::new();
    for field in fields {
        for term in terms(&normalized(&field.text)) {
            let weight = weights.entry(term).or_default();
            *weight = field.weight.max(*weight);
        }
    }
    weights
}

pub(crate) fn doc_terms(r: &Record) -> BTreeMap<String, i64> {
    weights(r.search_fields())
}
pub(crate) fn task_terms(t: &Task) -> BTreeMap<String, i64> {
    weights(t.search_fields())
}

pub(crate) async fn index(tx: &mut Tx<'_>, p: &str, r: &Record) -> Result<()> {
    let weights = doc_terms(r);
    query("DELETE FROM knowledge_terms WHERE project_id=$1 AND doc_key=$2")
        .bind(p)
        .bind(&r.key)
        .execute(&mut **tx)
        .await?;
    store_terms(tx, p, Key::Doc(&r.key), weights).await
}
enum Key<'a> {
    Doc(&'a str),
    Task(i64),
}
pub(crate) fn search_text(r: &Task) -> String {
    r.search_fields().map(|f| normalized(&f.text)).join("\n")
}
pub(crate) async fn index_task(tx: &mut Tx<'_>, p: &str, r: &Task) -> Result<()> {
    let weights = task_terms(r);
    query("UPDATE tasks SET search_text=$1 WHERE project_id=$2 AND item=$3")
        .bind(search_text(r))
        .bind(p)
        .bind(r.item)
        .execute(&mut **tx)
        .await?;
    query("DELETE FROM work_terms WHERE project_id=$1 AND item=$2")
        .bind(p)
        .bind(r.item)
        .execute(&mut **tx)
        .await?;
    store_terms(tx, p, Key::Task(r.item), weights).await
}
async fn store_terms(
    tx: &mut Tx<'_>,
    p: &str,
    key: Key<'_>,
    weights: BTreeMap<String, i64>,
) -> Result<()> {
    let target = match key {
        Key::Doc(_) => "knowledge_terms(project_id,doc_key,term,weight)",
        Key::Task(_) => "work_terms(project_id,item,term,weight)",
    };
    let terms: Vec<_> = weights.into_iter().collect();
    for chunk in terms.chunks(200) {
        let values = (0..chunk.len())
            .map(|i| format!("($1,$2,${},${})", 3 + 2 * i, 4 + 2 * i))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!("INSERT INTO {target} VALUES {values}");
        // Key selects a fixed target. Each term adds two numbered slots.
        let q = query(sqlx::AssertSqlSafe(sql)).bind(p);
        let mut q = match key {
            Key::Doc(k) => q.bind(k),
            Key::Task(i) => q.bind(i),
        };
        for (word, weight) in chunk {
            q = q.bind(word).bind(*weight);
        }
        q.execute(&mut **tx).await?;
    }
    Ok(())
}
