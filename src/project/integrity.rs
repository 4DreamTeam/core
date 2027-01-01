//! Reconstruct the Knowledge visible at each revision's sequence boundary.
//! Equal timestamps are common and cannot establish ordering.
use super::*;
use serde_json::Value;
use sqlx::Row;

async fn binding_at(tx: &mut Tx<'_>, p: &str, key: &str, seq: i64) -> Result<(Binding, bool)> {
    let (record_id, version, _, archived) = knowledge::binding_at(tx, p, key, seq).await?;
    Ok((Binding { record_id, version }, archived))
}

pub(crate) async fn inspect(tx: &mut Tx<'_>, p: &str) -> Result<i64> {
    let generation: i64 = query_scalar("SELECT generation FROM projects WHERE project_id=$1")
        .bind(p)
        .fetch_one(&mut **tx)
        .await?;
    // Work references invalidate Knowledge cursors too, so event numbers can have gaps.
    let last: i64 =
        query_scalar("SELECT COALESCE(MAX(seq),0) FROM knowledge_events WHERE project_id=$1")
            .bind(p)
            .fetch_one(&mut **tx)
            .await?;
    ensure!(last <= generation, "invalid_knowledge_sequence");
    let mut previous: Option<Project> = None;
    let mut boundary = 0;
    loop {
        let Some(row) = sqlx::query(
            "SELECT version,actor_id,changed_at_ms,origin,reason,mutation_id,restored_from,
                    changed_fields,snapshot,bindings,knowledge_seq
             FROM project_revisions WHERE project_id=$1 AND version>$2 ORDER BY version LIMIT 1",
        )
        .bind(p)
        .bind(previous.as_ref().map_or(0, |s| s.version))
        .fetch_optional(&mut **tx)
        .await?
        else {
            break;
        };
        let raw: String = row.try_get("snapshot")?;
        let state: Project = serde_json::from_str(&raw)?;
        state.validate()?;
        let seq: i64 = row.try_get("knowledge_seq")?;
        let origin: String = row.try_get("origin")?;
        let actor: String = row.try_get("actor_id")?;
        let source: Option<i64> = row.try_get("restored_from")?;
        let id: Option<String> = row.try_get("mutation_id")?;
        let reason: String = row.try_get("reason")?;
        validate_reason(&reason)?;
        let fields = read_fields(row.try_get("changed_fields")?, previous.is_none())?;
        ensure!(
            row.try_get::<i64, _>("version")? == state.version
                && (boundary..=generation).contains(&seq)
                && uuid::Uuid::parse_str(&actor).is_ok()
                && row.try_get::<i64, _>("changed_at_ms")? > 0,
            "invalid_project_history"
        );
        if let Some(old) = &previous {
            ensure!(
                state.version == old.version + 1
                    && id.as_ref().is_some_and(|i| crate::valid_text(i, 128))
                    && !fields.is_empty()
                    && fields == state.changed_fields(old),
                "invalid_project_change"
            );
            match (origin.as_str(), source) {
                ("update", None) => (),
                ("restore", Some(v)) if v > 0 && v < state.version => {
                    let target = load(tx, p, Some(v)).await?;
                    ensure!(
                        state.changed_fields(&target).is_empty(),
                        "invalid_project_restore"
                    );
                }
                ("archive", None) => {
                    let mut retained = vec![];
                    for link in &old.important_knowledge {
                        if !binding_at(tx, p, &link.key, seq).await?.1 {
                            retained.push(link.clone());
                        }
                    }
                    ensure!(
                        !reason.is_empty()
                            && fields == [Field::ImportantKnowledge]
                            && retained == state.important_knowledge,
                        "invalid_project_archive"
                    );
                }
                _ => bail!("invalid_project_origin"),
            }
        } else {
            ensure!(
                origin == "init"
                    && state.version == 1
                    && fields == FIELDS
                    && id.is_none()
                    && source.is_none()
                    && seq == 0
                    && state.important_knowledge.is_empty()
                    && !state.require_review_by_default
                    && state.user_instructions.is_empty(),
                "invalid_initial_project"
            );
        }
        let bindings: Bindings = serde_json::from_str(&row.try_get::<String, _>("bindings")?)?;
        ensure!(
            bindings.len() == state.important_knowledge.len(),
            "invalid_project_bindings"
        );
        for link in &state.important_knowledge {
            let (actual, archived) = binding_at(tx, p, &link.key, seq).await?;
            ensure!(
                !archived && bindings.get(&link.key) == Some(&actual),
                "invalid_project_binding"
            );
        }
        boundary = seq;
        previous = Some(state);
    }
    let current = previous.ok_or_else(|| crate::Error::from_code("missing_project_history"))?;
    for link in &current.important_knowledge {
        knowledge::require_active(tx, p, &link.key).await?;
    }
    Ok(current.version)
}

/// Standalone stores every successful command alongside its effects. Match
/// both directions so truncating the newest revision cannot silently rewind it.
pub(crate) async fn check_receipts(tx: &mut Tx<'_>, p: &str, version: i64) -> Result<()> {
    use futures_util::TryStreamExt;
    let mut rows = query_as::<_, (String, Option<i64>, Option<String>, Option<String>)>(
        "SELECT r.result,h.version,h.origin,h.changed_fields FROM receipts r
         LEFT JOIN project_revisions h USING(project_id,actor_id,mutation_id)
         WHERE r.project_id=$1",
    )
    .bind(p)
    .fetch(&mut **tx);
    let mut matched = 0;
    while let Some((raw, stored, origin, fields)) = rows.try_next().await? {
        let answer: Value = serde_json::from_str(&raw)?;
        ensure!(answer["replayed"] == false, "invalid_receipt_result");
        let expected = if answer["changedFields"].is_array() && answer["changed"] == true {
            ensure!(
                matches!(origin.as_deref(), Some("update" | "restore"))
                    && fields
                        .as_deref()
                        .is_some_and(|s| serde_json::from_str::<Value>(s)
                            .is_ok_and(|v| v == answer["changedFields"])),
                "invalid_project_receipt"
            );
            answer["version"].as_i64()
        } else if let Some(v) = answer["projectVersion"].as_i64() {
            ensure!(
                origin.as_deref() == Some("archive"),
                "invalid_archive_receipt"
            );
            Some(v)
        } else {
            None
        };
        ensure!(stored == expected, "invalid_project_receipt");
        matched += i64::from(stored.is_some());
    }
    ensure!(matched == version - 1, "missing_project_receipt");
    Ok(())
}
