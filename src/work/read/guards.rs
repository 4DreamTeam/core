//! Extra facts for action-bearing cards only. At most one query per guard
//! across the batch, using the same project snapshot as the cards.
use super::*;

pub(super) async fn load(
    tx: &mut Tx<'_>,
    p: &str,
    access: &Access,
    items: &[Request],
    tasks: &mut BTreeMap<i64, Loaded>,
) -> Result<()> {
    let mut reopen = Vec::new();
    let mut reports = Vec::new();
    for req in items {
        if !matches!(req.read, None | Some(Read::Card { .. })) {
            continue;
        }
        let Some(Loaded { task, .. }) = tasks.get(&req.item) else {
            continue;
        };
        if task.closed() && task.parent.is_some() {
            reopen.push(task.item);
        }
        if matches!(access, Access::Grants(_)) && task.current_report_in("in_review") {
            let id = task
                .current_report()
                .and_then(|r| r.report_id.clone())
                .ok_or_else(|| crate::Error::from_code("invalid_report"))?;
            reports.push(id);
        }
    }

    if !reopen.is_empty() {
        // Carry the requested item through every level. UNION bounds recursion
        // even if a damaged hierarchy contains a cycle.
        let sql = format!(
            "WITH RECURSIVE chain(root,item,parent,status,archived) AS (
                SELECT t.item,a.item,a.parent,a.status,a.archived
                FROM tasks t JOIN tasks a ON a.project_id=t.project_id AND a.item=t.parent
                WHERE t.project_id=$1 AND t.item IN ({})
                UNION
                SELECT c.root,a.item,a.parent,a.status,a.archived
                FROM chain c JOIN tasks a ON a.project_id=$1 AND a.item=c.parent
             ) SELECT root,status,archived FROM chain",
            params(reopen.len())
        );
        let mut q = query_as::<_, (i64, String, i64)>(sqlx::AssertSqlSafe(sql)).bind(p);
        for item in reopen {
            q = q.bind(item);
        }
        for (root, status, archived) in q.fetch_all(&mut **tx).await? {
            if rules::ancestor_closed(&status, archived != 0, false) {
                tasks
                    .get_mut(&root)
                    .expect("requested root")
                    .facts
                    .graph
                    .ancestor_closed = true;
            }
        }
    }

    if !reports.is_empty() {
        // Report IDs are unique per project. Never scan historical reports or
        // treat other attachments on this task as review requirements.
        let sql = format!(
            "SELECT item,cycle_id,report_id,data FROM work_reports
             WHERE project_id=$1 AND report_id IN ({})",
            params(reports.len())
        );
        let mut q = query(sqlx::AssertSqlSafe(sql)).bind(p);
        for id in &reports {
            q = q.bind(id);
        }
        let rows = q.fetch_all(&mut **tx).await?;
        ensure!(rows.len() == reports.len(), "invalid_report");
        for row in rows {
            let entry = tasks
                .get_mut(&row.try_get::<i64, _>("item")?)
                .ok_or_else(|| crate::Error::from_code("invalid_report"))?;
            ensure!(
                entry.task.cycle_id == row.try_get::<&str, _>("cycle_id")?
                    && entry.task.is_current(Some(row.try_get("report_id")?)),
                "invalid_report"
            );
            entry.facts.graph.report_unavailable =
                !rules::materials_available(row.try_get("data")?, access, |_| {})?;
        }
    }
    Ok(())
}
