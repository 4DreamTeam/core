//! Project search. The domains supply fields and grants, this module owns matching and ranking.
mod index;
mod result;
pub use result::*;
#[cfg(test)]
mod tests;
use crate::Result;
use crate::{
    Engine, Page, Permission, Tx,
    knowledge::{self, Access, Level},
    pagination, params,
    work::{AttentionReason, Status, Task},
};
pub(crate) use index::{Field, doc_terms, index, index_task, search_text, task_terms};
use rust_stemmers::{Algorithm, Stemmer};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sqlx::{Row, query, query_scalar};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static RU: LazyLock<Stemmer> = LazyLock::new(|| Stemmer::create(Algorithm::Russian));
static EN: LazyLock<Stemmer> = LazyLock::new(|| Stemmer::create(Algorithm::English));
fn stem(word: &str) -> String {
    if word.chars().all(|c| matches!(c, 'а'..='я' | 'ё')) {
        RU.stem(word).into_owned()
    } else if word.bytes().all(|c| c.is_ascii_lowercase()) {
        EN.stem(word).into_owned()
    } else {
        word.into()
    }
}
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
}
pub(crate) fn normalized(s: &str) -> String {
    s.nfkc().collect::<String>().trim().to_lowercase()
}

fn typo(a: &str, b: &str) -> bool {
    if a.len().abs_diff(b.len()) > 4
        || !a.chars().all(char::is_alphabetic)
        || !b.chars().all(char::is_alphabetic)
    {
        return false;
    }
    let x: Vec<_> = a.chars().collect();
    let y: Vec<_> = b.chars().collect();
    if !(5..=48).contains(&x.len()) || x.len().abs_diff(y.len()) > 1 {
        return false;
    }
    let n = x.iter().zip(&y).take_while(|(a, b)| a == b).count();
    match x.len().cmp(&y.len()) {
        std::cmp::Ordering::Greater => x[n + 1..] == y[n..],
        std::cmp::Ordering::Less => x[n..] == y[n + 1..],
        std::cmp::Ordering::Equal => {
            n < x.len()
                && (x[n + 1..] == y[n + 1..]
                    || (n + 1 < x.len()
                        && x[n] == y[n + 1]
                        && x[n + 1] == y[n]
                        && x[n + 2..] == y[n + 2..]))
        }
    }
}

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Lifecycle filter within a single search scope.")]
pub enum Lifecycle {
    #[default]
    #[cfg_attr(doc, doc = "Exclude archived entries by default.")]
    Active,
    #[cfg_attr(doc, doc = "Only archived entries.")]
    Archived,
    #[cfg_attr(doc, doc = "Include both lifecycle states.")]
    All,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(doc, doc = "Select one result domain per cursor.")]
pub enum Scope {
    #[cfg_attr(doc, doc = "Visible documents.")]
    Knowledge,
    #[cfg_attr(doc, doc = "Project tasks.")]
    Work,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[cfg_attr(doc, doc = "Search one project area under current read permissions.")]
pub struct Search {
    #[cfg_attr(doc, doc = "Requested hit type.")]
    pub scope: Scope,
    #[cfg_attr(doc, doc = "Up to 512 characters. Double quotes group a phrase.")]
    pub query: String,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Active by default.")]
    pub lifecycle: Lifecycle,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "usize", transform = crate::pagination::limit_schema)]
    #[cfg_attr(doc, doc = "Page size from 1 to 50, default 20.")]
    pub limit: Option<usize>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(
        doc,
        doc = "Opaque cursor from the same query, absent on the first page."
    )]
    pub after: Option<String>,
}

fn parse(q: &str) -> Result<(Vec<String>, Vec<String>)> {
    ensure!(
        !q.is_empty()
            && q.chars().count() <= 512
            && !q.contains('\0')
            && q.matches('"').count().is_multiple_of(2),
        "invalid_query"
    );
    let mut phrases = vec![];
    let mut tokens = vec![];
    for (i, part) in q.split('"').enumerate() {
        if i % 2 == 1 {
            ensure!(!part.trim().is_empty(), "invalid_phrase");
            phrases.push(part.trim().to_owned());
        }
        for w in words(part) {
            ensure!(w.len() <= 256, "invalid_term");
            tokens.push(w.to_string());
        }
    }
    ensure!((1..=24).contains(&tokens.len()), "invalid_term_count");
    Ok((tokens, phrases))
}

impl Engine {
    /// Search one scope with project read permission in any feature profile.
    /// Supply words or quoted phrases. The default lifecycle excludes archived
    /// records. Pass 1–50 items (default 20) and reuse the returned cursor as
    /// `after` with unchanged conditions.
    /// Knowledge grants and lifecycle filters apply before paging. Returns
    /// query validation errors or `invalid_cursor` for an incompatible continuation.
    ///
    /// ```no_run
    /// # async fn example(engine: &fourdt_core::Engine) -> fourdt_core::Result<()> {
    /// use fourdt_core::search::{Search, Scope, SearchHit};
    /// let page = engine.search(Search {
    ///     scope: Scope::Knowledge, query: "release".into(),
    ///     lifecycle: Default::default(), limit: Some(10), after: None,
    /// }).await?;
    /// for hit in page.items {
    ///     match hit {
    ///         SearchHit::Knowledge(doc) => println!("{}", doc.key),
    ///         SearchHit::Work(task) => println!("#{}", task.item),
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn search(&self, request: Search) -> Result<Page<SearchHit>> {
        let q = normalized(&request.query)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let (tokens, phrases) = parse(&q)?;
        let mut tx = self.begin(Permission::Read).await?;
        let p = self.scope.project_id();
        let access = self.visibility(&mut tx).await?;
        let work = matches!(request.scope, Scope::Work);
        let generation = if work {
            query_scalar::<_, i64>("SELECT generation FROM work_state WHERE project_id=$1")
                .bind(p)
                .fetch_one(&mut *tx)
                .await?
        } else {
            0
        };
        let (start, n, tag) = pagination::page(
            &mut tx,
            &self.scope,
            &access,
            ("search", &q, request.lifecycle, work, generation),
            request.after.as_deref(),
            request.limit,
        )
        .await?;
        let corpus = Corpus {
            project: p,
            work,
            access: &access,
            lifecycle: request.lifecycle,
        };
        let ranked = corpus.rank(&mut tx, &tokens, phrases.is_empty()).await?;
        let mut page = SearchPage {
            range: start..start + n,
            matched: 0,
            items: vec![],
        };
        for (key, hit) in ranked {
            // Without phrases every visible ranked hit counts. Skip earlier
            // hits and detect continuation without loading their snapshots.
            if phrases.is_empty() && !page.range.contains(&page.matched) {
                page.matched += 1;
            } else {
                corpus
                    .consider(&mut tx, &key, &hit, &phrases, &mut page)
                    .await?;
            }
            if page.matched > page.range.end {
                break;
            }
        }
        tx.commit().await?;
        let next = pagination::next(&tag, page.range.end, page.matched)?;
        Ok(Page {
            items: page.items,
            next_cursor: next,
        })
    }
}

struct SearchPage {
    range: std::ops::Range<usize>,
    matched: usize,
    items: Vec<SearchHit>,
}

impl SearchPage {
    // Only count hits that passed the phrase filter. The first match past
    // the page proves continuation but never needs a fragment.
    fn push_match(&mut self, render: impl FnOnce() -> SearchHit) {
        if self.range.contains(&self.matched) {
            self.items.push(render());
        }
        self.matched += 1;
    }
}

struct Corpus<'a> {
    project: &'a str,
    work: bool,
    access: &'a Access,
    lifecycle: Lifecycle,
}

#[derive(Default)]
struct Hit {
    score: i64,
    approximate: bool,
    terms: BTreeSet<String>,
}

struct Candidate {
    score: i64,
    approximate: bool,
    term: String,
}

impl Candidate {
    fn improves(&self, other: &Self) -> bool {
        // Exact candidates are visited first and always beat spelling corrections.
        self.approximate == other.approximate
            && (self.score > other.score || (self.score == other.score && self.term < other.term))
    }
}

impl Corpus<'_> {
    async fn rank(
        &self,
        tx: &mut Tx<'_>,
        tokens: &[String],
        allow_typos: bool,
    ) -> Result<Vec<(String, Hit)>> {
        let mut hits = BTreeMap::<String, Hit>::new();
        let mut dictionary = None;
        // Relax spelling only after the entire exact intersection is empty.
        for approximate in [false, true] {
            if approximate && (!hits.is_empty() || !allow_typos) {
                break;
            }
            for (i, token) in tokens.iter().enumerate() {
                let mut candidates = BTreeMap::new();
                let previous = (i > 0).then_some(&hits);
                let names = BTreeSet::from([token.clone(), stem(token)]);
                self.collect(tx, token, names, false, previous, &mut candidates)
                    .await?;
                if approximate && (5..=48).contains(&token.chars().count()) {
                    if dictionary.is_none() {
                        let sql = if self.work {
                            "SELECT DISTINCT term FROM work_terms WHERE project_id=$1"
                        } else {
                            "SELECT DISTINCT term FROM knowledge_terms WHERE project_id=$1"
                        };
                        dictionary = Some(
                            query_scalar::<_, String>(sql)
                                .bind(self.project)
                                .fetch_all(&mut **tx)
                                .await?,
                        );
                    }
                    let names = dictionary
                        .iter()
                        .flatten()
                        .filter(|word| typo(token, word))
                        .cloned()
                        .collect();
                    self.collect(tx, token, names, true, previous, &mut candidates)
                        .await?;
                }
                hits.retain(|key, _| candidates.contains_key(key));
                for (key, candidate) in candidates {
                    let entry = hits.entry(key).or_default();
                    entry.score += candidate.score;
                    entry.approximate |= candidate.approximate;
                    entry.terms.insert(candidate.term);
                }
                if hits.is_empty() {
                    break;
                }
            }
        }
        let mut ranked: Vec<_> = hits.into_iter().collect();
        ranked.sort_by(|(a, x), (b, y)| {
            x.approximate
                .cmp(&y.approximate)
                .then(y.score.cmp(&x.score))
                .then(a.cmp(b))
        });
        Ok(ranked)
    }

    async fn collect(
        &self,
        tx: &mut Tx<'_>,
        token: &str,
        names: BTreeSet<String>,
        approximate: bool,
        previous: Option<&BTreeMap<String, Hit>>,
        candidates: &mut BTreeMap<String, Candidate>,
    ) -> Result<()> {
        let names: Vec<_> = names.into_iter().collect();
        for chunk in names.chunks(200) {
            let sql = if self.work {
                format!("SELECT CAST(t.item AS TEXT) AS target,t.weight,t.term,k.archived
                         FROM work_terms t JOIN tasks k ON k.project_id=t.project_id AND k.item=t.item
                         WHERE t.project_id=$1 AND t.term IN ({})",params(chunk.len()))
            } else {
                format!("SELECT t.doc_key AS target,t.weight,t.term,k.archived
                         FROM knowledge_terms t JOIN knowledge k ON k.project_id=t.project_id AND k.doc_key=t.doc_key
                         WHERE t.project_id=$1 AND t.term IN ({})",params(chunk.len()))
            };
            // Both templates interpolate only numbered slots for up to 200 terms.
            let mut stmt = query(sqlx::AssertSqlSafe(sql)).bind(self.project);
            for term in chunk {
                stmt = stmt.bind(term);
            }
            for row in stmt.fetch_all(&mut **tx).await? {
                let key: String = row.try_get("target")?;
                let archived: i64 = row.try_get("archived")?;
                if previous.is_some_and(|hits| !hits.contains_key(&key))
                    || (!self.work && !self.access.can(&key, Level::Read))
                    || matches!(
                        (self.lifecycle, archived),
                        (Lifecycle::Active, 1) | (Lifecycle::Archived, 0)
                    )
                {
                    continue;
                }
                let term: String = row.try_get("term")?;
                let weight: i64 = row.try_get("weight")?;
                let candidate = Candidate {
                    score: weight * 10 + i64::from(term == token) * 2,
                    term,
                    approximate,
                };
                if candidates
                    .get(&key)
                    .is_none_or(|old| candidate.improves(old))
                {
                    candidates.insert(key, candidate);
                }
            }
        }
        Ok(())
    }

    async fn consider(
        &self,
        tx: &mut Tx<'_>,
        key: &str,
        hit: &Hit,
        phrases: &[String],
        page: &mut SearchPage,
    ) -> Result<()> {
        #[cfg(test)]
        tests::loaded(key);
        if self.work {
            let item = key
                .parse::<i64>()
                .map_err(|_| crate::Error::from_code("invalid_request"))?;
            let data: String =
                query_scalar("SELECT snapshot FROM tasks WHERE project_id=$1 AND item=$2")
                    .bind(self.project)
                    .bind(item)
                    .fetch_one(&mut **tx)
                    .await?;
            let task: Task<AttentionReason> = serde_json::from_str(&data)?;
            let fields = task.search_fields();
            if matches_phrases(&fields, phrases) {
                let status = Status::parse(&task.status)?;
                page.push_match(|| {
                    #[cfg(test)]
                    tests::rendered(item.to_string());
                    let fragment = fields.iter().find_map(|field| {
                        fragment(&field.text, &hit.terms).map(|(line, offset, text)| TaskFragment {
                            field: field.name,
                            line,
                            offset,
                            text,
                        })
                    });
                    SearchHit::Work(TaskHit {
                        item,
                        title: task.title.clone(),
                        status,
                        version: task.version,
                        archived: task.archived(),
                        approximate: hit.approximate,
                        fragment,
                    })
                });
            }
        } else {
            let (record, version, archived) = knowledge::load(tx, self.project, key).await?;
            if phrases.is_empty() || matches_phrases(&record.search_fields(), phrases) {
                page.push_match(|| {
                    #[cfg(test)]
                    tests::rendered(key.into());
                    SearchHit::Knowledge(DocumentHit {
                        key: key.into(),
                        title: record.title,
                        version,
                        archived,
                        approximate: hit.approximate,
                        fragment: fragment(&record.body, &hit.terms)
                            .map(|(line, _, text)| DocumentFragment { line, text }),
                    })
                });
            }
        }
        Ok(())
    }
}

fn matches_phrases<N>(fields: &[Field<'_, N>], phrases: &[String]) -> bool {
    if phrases.is_empty() {
        return true;
    }
    let joined: Vec<_> = fields
        .iter()
        .map(|field| {
            normalized(&field.text)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    phrases
        .iter()
        .all(|phrase| joined.iter().any(|text| text.contains(phrase)))
}

fn fragment(body: &str, terms: &BTreeSet<String>) -> Option<(usize, usize, String)> {
    body.lines().enumerate().find_map(|(line, s)| {
        let folded = normalized(s);
        let pos = terms.iter().filter_map(|term| folded.find(term)).min()?;
        let offset = folded[..pos].chars().count().saturating_sub(60);
        let text = s.trim().chars().skip(offset).take(200).collect::<String>();
        Some((line + 1, offset, text))
    })
}
