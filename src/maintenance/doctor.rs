use crate::Result;
use crate::{Tx, knowledge::Record, markdown, params, search, storage, work::Task};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{Row, query, query_as, query_scalar};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Complete administrative snapshot including archived and restricted records.
/// Available in every profile. See [`crate::Core::verify_project`] for authorization.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectReport {
    /// True on success. Failed checks return an error instead of a partial report.
    pub ok: bool,
    /// Database layout version.
    pub schema_version: i64,
    /// Permanent identity of the checked project.
    #[serde(serialize_with = "project_uuid")]
    pub project_id: Uuid,
    /// Current Project context revision.
    pub project_version: i64,
    /// Number of Work tasks.
    pub tasks: i64,
    /// Number of Knowledge documents.
    pub knowledge: i64,
    /// Number of Knowledge revisions across those documents.
    pub knowledge_revisions: i64,
    /// Number of Work activity events.
    pub activity: i64,
    /// Next available Work item number, starting at one.
    pub next_item: i64,
}

fn project_uuid<S: serde::Serializer>(
    id: &Uuid,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

pub(crate) async fn inspect(tx: &mut Tx<'_>, p: &str, rebuild: bool) -> Result<ProjectReport> {
    let (next, max_item): (i64, i64) = query_as(
        "SELECT next_item,(SELECT COALESCE(MAX(item),0) FROM tasks WHERE project_id=$1)
         FROM work_state WHERE project_id=$1",
    )
    .bind(p)
    .fetch_one(&mut **tx)
    .await?;
    let host: String = query_scalar("SELECT host FROM core_schema WHERE singleton=1")
        .fetch_one(&mut **tx)
        .await?;
    ensure!(max_item.checked_add(1) == Some(next), "invalid_numbering");
    let project_version = crate::project::integrity::inspect(tx, p).await?;
    if host == "standalone" {
        crate::project::integrity::check_receipts(tx, p, project_version).await?;
    }

    let mut revisions = 0_i64;
    let mut rows = query_as::<_, (String, i64, String, String, i64, String, i64, i64)>(
        "SELECT r.doc_key,r.version,r.snapshot,r.kind,r.text_version,e.action,e.version,e.seq
         FROM knowledge_revisions r JOIN knowledge_events e USING(project_id,doc_key,event_id)
         WHERE r.project_id=$1 ORDER BY r.doc_key,r.version",
    )
    .bind(p)
    .fetch(&mut **tx);
    let mut previous = None;
    while let Some((key, v, raw, kind, source, action, event_version, seq)) =
        rows.try_next().await?
    {
        let r: Record = serde_json::from_str(&raw)?;
        let mut checked = r.clone();
        checked.normalize()?;
        ensure!(
            checked == r && key == r.key && action == kind && event_version == v,
            "invalid_knowledge_revision"
        );
        let archived = kind == "archived";
        if v == 1 {
            ensure!(kind == "created" && source == 1, "missing_creation");
        } else {
            let Some((last, last_v, text, was_archived, prior_seq)) = previous else {
                bail!("missing_prior_state")
            };
            let last: Record = last;
            ensure!(
                last.key == key
                    && last_v == v - 1
                    && seq > prior_seq
                    && kind != "created"
                    && was_archived == (kind == "restored"),
                "invalid_transition"
            );
            if archived || kind == "restored" {
                ensure!(r == last && text == source, "invalid_transition_text");
            }
        }
        previous = Some((r, v, source, archived, seq));
        revisions += 1;
    }
    drop(rows);
    ensure!(
        revisions
            == query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM knowledge_revisions WHERE project_id=$1"
            )
            .bind(p)
            .fetch_one(&mut **tx)
            .await?,
        "missing_revision_event"
    );
    for (reason,sql) in [
        ("invalid_knowledge_history","SELECT 1 FROM knowledge k LEFT JOIN knowledge_revisions r USING(project_id,doc_key,version)
         WHERE k.project_id=$1 AND (r.kind IS NULL OR k.archived<>CASE WHEN r.kind='archived' THEN 1 ELSE 0 END
         OR (SELECT COUNT(*) FROM knowledge_revisions h WHERE h.project_id=k.project_id AND h.doc_key=k.doc_key)<>k.version) LIMIT 1"),
        ("invalid_active_edge","SELECT 1 FROM knowledge_edges e JOIN knowledge a ON e.project_id=a.project_id AND e.parent=a.doc_key
            JOIN knowledge b ON e.project_id=b.project_id AND e.child=b.doc_key WHERE e.project_id=$1 AND e.active=1 AND (a.archived=1 OR b.archived=1) LIMIT 1"),
        ("invalid_blocker","SELECT 1 FROM work_blockers b JOIN tasks t USING(project_id,item) WHERE b.project_id=$1 AND b.resolution IS NULL AND t.status<>'blocked' LIMIT 1"),
        ("invalid_parent","SELECT 1 FROM tasks t LEFT JOIN tasks a ON t.project_id=a.project_id AND t.parent=a.item WHERE t.project_id=$1 AND t.parent IS NOT NULL AND (a.item IS NULL OR (a.archived=1 AND t.archived=0)) LIMIT 1"),
        ("invalid_receipt","SELECT 1 FROM receipts WHERE project_id=$1 AND length(request_hash)<>64 LIMIT 1"),
        ("invalid_cycle_outcome","SELECT 1 FROM work_cycles WHERE project_id=$1 AND
           ((ended_us IS NULL AND outcome IS NOT NULL) OR (ended_us IS NOT NULL AND (outcome IS NULL OR outcome NOT IN ('done','cancelled')))) LIMIT 1"),
        ("invalid_report_order","SELECT 1 FROM work_reports WHERE project_id=$1 GROUP BY project_id,item HAVING MAX(ordinal)<>COUNT(*) LIMIT 1"),
    ] {
        ensure!(query(sql).bind(p).fetch_optional(&mut **tx).await?.is_none(),reason);
    }
    let edges: Vec<(String, String)> =
        query_as("SELECT parent,child FROM knowledge_edges WHERE project_id=$1 AND active=1")
            .bind(p)
            .fetch_all(&mut **tx)
            .await?;
    ensure!(
        crate::graph::Topology::build(edges, []).is_some(),
        "knowledge_cycle"
    );
    let edges:Vec<(i64,i64)>=query_as("SELECT item,parent FROM tasks WHERE project_id=$1 AND parent IS NOT NULL UNION SELECT target,item FROM work_dependencies WHERE project_id=$1").bind(p).fetch_all(&mut **tx).await?;
    ensure!(
        crate::graph::Topology::build(edges, []).is_some(),
        "work_cycle"
    );
    let docs = documents(tx, p, rebuild).await?;
    let (tasks, events) = tasks(tx, p, rebuild).await?;
    ensure!(tasks == max_item, "task_number_gap");
    for sql in [
        "SELECT requirements FROM receipts WHERE project_id=$1",
        "SELECT details FROM knowledge_events WHERE project_id=$1",
    ] {
        let mut rows = query_scalar::<_, String>(sql).bind(p).fetch(&mut **tx);
        while let Some(raw) = rows.try_next().await? {
            let data: Value = serde_json::from_str(&raw)?;
            if sql.contains("SELECT requirements") {
                let _: crate::Requirements = serde_json::from_str(&raw)?;
            }
            ensure!(
                data.is_object() || (sql.contains("knowledge_events") && data.is_null()),
                "invalid_history_json"
            );
        }
    }
    Ok(ProjectReport {
        ok: true,
        schema_version: storage::SCHEMA,
        project_id: Uuid::parse_str(p)?,
        project_version,
        tasks,
        knowledge: docs,
        knowledge_revisions: revisions,
        activity: events,
        next_item: next,
    })
}

async fn tasks(tx: &mut Tx<'_>, p: &str, rebuild: bool) -> Result<(i64, i64)> {
    let mut events = 0;
    let mut after = 0;
    let mut total = 0;
    loop {
        let rows=query("SELECT item,snapshot,title,status,parent,archived,priority,version,updated_at,epic_bucket,search_text,attention,assignee,updated_us,last_seq,last_activity
            FROM tasks WHERE project_id=$1 AND item>$2 ORDER BY item LIMIT 128")
            .bind(p).bind(after).fetch_all(&mut **tx).await?;
        if rows.is_empty() {
            break;
        }
        let last: i64 = rows.last().unwrap().try_get("item")?;
        let mut terms = BTreeMap::<i64, BTreeMap<String, i64>>::new();
        events += crate::work::integrity::inspect(tx, p, after, last, &rows).await?;
        if !rebuild {
            let mut stream=query_as::<_,(i64,String,i64)>("SELECT item,term,weight FROM work_terms WHERE project_id=$1 AND item>$2 AND item<=$3")
                .bind(p).bind(after).bind(last).fetch(&mut **tx);
            while let Some((i, k, w)) = stream.try_next().await? {
                terms.entry(i).or_default().insert(k, w);
            }
        }
        for row in rows {
            let mut t: Task = serde_json::from_str(&row.try_get::<String, _>("snapshot")?)?;
            t.validate()?;
            ensure!(
                t.item == row.try_get::<i64, _>("item")?
                    && t.assignee_user_id == row.try_get::<Option<String>, _>("assignee")?
                    && t.updated_at == row.try_get::<i64, _>("updated_us")? / 1000
                    && t.title == row.try_get::<String, _>("title")?
                    && t.status == row.try_get::<String, _>("status")?
                    && t.parent == row.try_get::<Option<i64>, _>("parent")?
                    && t.version == row.try_get::<i64, _>("version")?
                    && t.updated_at == row.try_get::<i64, _>("updated_at")?
                    && t.bucket() == row.try_get::<String, _>("epic_bucket")?
                    && i64::from(t.archived_at.is_some()) == row.try_get::<i64, _>("archived")?
                    && t.priority.map_or(0, |x| x as i64) == row.try_get::<i64, _>("priority")?,
                "task_snapshot_mismatch"
            );
            let saved = std::mem::take(&mut t.attention);
            let rank = crate::work::attention(tx, p, &mut t).await?;
            if rebuild {
                if saved != t.attention || rank != row.try_get::<i64, _>("attention")? {
                    query(
                        "UPDATE tasks SET snapshot=$1,attention=$2 WHERE project_id=$3 AND item=$4",
                    )
                    .bind(serde_json::to_string(&t)?)
                    .bind(rank)
                    .bind(p)
                    .bind(t.item)
                    .execute(&mut **tx)
                    .await?;
                }
                search::index_task(tx, p, &t).await?;
            } else {
                ensure!(
                    saved == t.attention && rank == row.try_get::<i64, _>("attention")?,
                    "work_attention_mismatch"
                );
                ensure!(
                    terms.remove(&t.item).unwrap_or_default() == search::task_terms(&t)
                        && row.try_get::<String, _>("search_text")? == search::search_text(&t),
                    "work_search_mismatch"
                );
            }
            total += 1;
        }
        after = last;
    }
    Ok((total, events))
}

async fn documents(tx: &mut Tx<'_>, p: &str, rebuild: bool) -> Result<i64> {
    let mut after = String::new();
    let mut count = 0;
    loop {
        let rows=query("SELECT k.doc_key,k.title,k.body,k.summary,k.tags,k.outline,k.lines,k.body_bytes,r.snapshot
            FROM knowledge k JOIN knowledge_revisions r USING(project_id,doc_key,version)
            WHERE k.project_id=$1 AND k.doc_key>$2 ORDER BY k.doc_key LIMIT 16")
            .bind(p).bind(&after).fetch_all(&mut **tx).await?;
        if rows.is_empty() {
            break;
        }
        let mut terms = BTreeMap::<String, BTreeMap<String, i64>>::new();
        if !rebuild {
            let sql = format!(
                "SELECT doc_key,term,weight FROM knowledge_terms WHERE project_id=$1 AND doc_key IN ({})",
                params(rows.len())
            );
            // Only the number of key slots varies (at most 16 rows).
            let mut q = query_as::<_, (String, String, i64)>(sqlx::AssertSqlSafe(sql)).bind(p);
            for row in &rows {
                q = q.bind(row.try_get::<String, _>("doc_key")?);
            }
            let mut stream = q.fetch(&mut **tx);
            while let Some((k, term, w)) = stream.try_next().await? {
                terms.entry(k).or_default().insert(term, w);
            }
        }
        for row in rows {
            let r: Record = serde_json::from_str(&row.try_get::<String, _>("snapshot")?)?;
            let mut copy = r.clone();
            copy.normalize()?;
            ensure!(
                copy == r
                    && r.key == row.try_get::<String, _>("doc_key")?
                    && r.title == row.try_get::<String, _>("title")?
                    && r.body == row.try_get::<String, _>("body")?
                    && r.summary.as_deref().unwrap_or_default()
                        == row.try_get::<String, _>("summary")?
                    && serde_json::to_string(&r.tags)? == row.try_get::<String, _>("tags")?
                    && r.body.len() as i64 == row.try_get::<i64, _>("body_bytes")?
                    && markdown::line_count(&r.body) as i64 == row.try_get::<i64, _>("lines")?,
                "knowledge_snapshot_mismatch"
            );
            let outline = serde_json::to_string(&markdown::outline(&r.body))?;
            if rebuild {
                search::index(tx, p, &r).await?;
                query("UPDATE knowledge SET outline=$1 WHERE project_id=$2 AND doc_key=$3")
                    .bind(outline)
                    .bind(p)
                    .bind(&r.key)
                    .execute(&mut **tx)
                    .await?;
            } else {
                ensure!(
                    outline == row.try_get::<String, _>("outline")?
                        && terms.remove(&r.key).unwrap_or_default() == search::doc_terms(&r),
                    "knowledge_search_mismatch"
                );
            }
            after = r.key;
            count += 1;
        }
    }
    ensure!(
        count
            == query_scalar::<_, i64>("SELECT COUNT(*) FROM knowledge WHERE project_id=$1")
                .bind(p)
                .fetch_one(&mut **tx)
                .await?,
        "missing_knowledge_snapshot"
    );
    Ok(count)
}
