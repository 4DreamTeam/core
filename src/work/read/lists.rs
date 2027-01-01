//! Cursor-bound views. Apply the page limit in storage except for links,
//! whose visibility has already been resolved in the batch.
use super::*;
use crate::Page;
use futures_util::TryStreamExt;

struct Window {
    start: usize,
    limit: usize,
    remaining: usize,
    tag: String,
}

impl Views<'_> {
    pub(super) async fn list(
        &self,
        tx: &mut Tx<'_>,
        loaded: &Loaded,
        read: &Read,
        option: &Projection,
        used: usize,
    ) -> Result<Selection> {
        let item = loaded.task.item;
        // The serialized selector (including host options) is part of cursor/2.
        let mut args = json!(read);
        if self.extended {
            args["projection"] = json!(option);
        }
        let after = args.as_object_mut().unwrap().remove("after").unwrap();
        let limit = args["limit"].as_u64().map(|v| v as usize);
        let (start, n, tag) = match page(
            tx,
            self.scope,
            self.access,
            ("work", loaded.generation, item, &args),
            after.as_str(),
            limit,
        )
        .await
        {
            Ok(data) => data,
            Err(e) => {
                return match e.code() {
                    "invalid_cursor" => Ok(Err(RowError::InvalidCursor)),
                    "invalid_limit" => Ok(Err(RowError::InvalidLimit)),
                    _ => Err(e),
                };
            }
        };
        if matches!(read, Read::References { .. }) {
            let items = loaded
                .links
                .iter()
                .skip(start)
                .take(n)
                .map(|l| Reference {
                    key: l.key.clone(),
                    relation_id: l.id.clone(),
                    kind: "references",
                    direction: "outgoing",
                })
                .collect();
            return Ok(Ok(WorkView::References(Page {
                items,
                next_cursor: next(&tag, start + n, loaded.links.len())?,
            })));
        }
        let window = Window {
            start,
            limit: n,
            remaining: RESPONSE_LIMIT - used,
            tag,
        };
        let task = &loaded.task;
        let filtered = matches!(read, Read::Activity { .. }) && !option.events.is_empty();
        let (select, filter) = list_query(read, filtered);
        let mut stmt = query_as::<_, (String, String)>(select)
            .bind(self.scope.project_id())
            .bind(task.item)
            .bind(filter)
            .bind(window.limit as i64 + 1)
            .bind(window.start as i64);
        if filtered {
            stmt = stmt.bind(serde_json::to_string(&option.events)?);
        }
        let mut rows = stmt.fetch(&mut **tx);
        let view = match read {
            Read::Activity { .. } => WorkView::Activity(
                window
                    .collect(&mut rows, |s, _| Stored::parse(decode(s, self.access)?))
                    .await?,
            ),
            Read::BlockerAnswers { .. } => WorkView::BlockerAnswers(
                window
                    .collect(&mut rows, |s, _| Stored::parse(decode(s, self.access)?))
                    .await?,
            ),
            Read::Blockers { .. } => WorkView::Blockers(
                window
                    .collect(&mut rows, |s, d| decode_blocker(s, d, self.access))
                    .await?,
            ),
            Read::Reports { .. } => WorkView::Reports(
                window
                    .collect(&mut rows, |s, d| {
                        let r = decode_report(s, d, self.access, task)?.into_inner();
                        Ok(ReportSummary {
                            report_id: r.report_id,
                            cycle_id: r.cycle_id,
                            at: r.at,
                            actor_id: r.actor_id,
                            version: r.version,
                            basis_version: r.basis_version,
                            decision: r.review.map(|v| match v {
                                Review::Accept { .. } => Decision::Accept,
                                Review::Rework { .. } => Decision::Rework,
                            }),
                            summary: r.result.chars().take(240).collect(),
                            current: r.current,
                        })
                    })
                    .await?,
            ),
            Read::Dependencies { .. } | Read::Dependents { .. } | Read::Children { .. } => {
                let page = window
                    .collect(&mut rows, |s, _| {
                        TaskSummary::from_task(serde_json::from_str::<Task<AttentionReason>>(s)?)
                    })
                    .await?;
                match read {
                    Read::Dependencies { .. } => WorkView::Dependencies(page),
                    Read::Dependents { .. } => WorkView::Dependents(page),
                    _ => WorkView::Children(page),
                }
            }
            _ => unreachable!("stored lists only"),
        };
        Ok(Ok(view))
    }
}

impl Window {
    async fn collect<T: Serialize>(
        &self,
        rows: &mut (impl TryStreamExt<Ok = (String, String), Error = sqlx::Error> + Unpin),
        parse: impl Fn(&str, &str) -> Result<T>,
    ) -> Result<Page<T>> {
        let mut bytes = 0;
        let mut items = Vec::new();
        let mut next_cursor = None;
        while let Some((data, detail)) = rows.try_next().await? {
            if items.len() == self.limit {
                // Look ahead without decoding the next page.
                let end = self.start + self.limit;
                next_cursor = next(&self.tag, end, end + 1)?;
                break;
            }
            let item = parse(&data, &detail)?;
            bytes += serde_json::to_vec(&item)?.len();
            ensure!(bytes <= self.remaining, "response_too_large");
            items.push(item);
        }
        Ok(Page { items, next_cursor })
    }
}

// $3 is always the selector, empty for unfiltered relationships. The host
// event filter is a PostgreSQL projection, separate from local MCP reads.
fn list_query(read: &Read, filtered: bool) -> (&'static str, &str) {
    match read {
        Read::Activity { cycle_id, .. } if filtered => (
            "SELECT event,'' FROM activity
             WHERE project_id=$1 AND item=$2 AND ($3='' OR cycle_id=$3)
               AND event::jsonb->>'event' IN (SELECT jsonb_array_elements_text($6::jsonb))
             ORDER BY seq DESC LIMIT $4 OFFSET $5",
            cycle_id.as_deref().unwrap_or_default(),
        ),
        Read::Activity { cycle_id, .. } => (
            "SELECT event,'' FROM activity
             WHERE project_id=$1 AND item=$2 AND ($3='' OR cycle_id=$3)
             ORDER BY seq DESC LIMIT $4 OFFSET $5",
            cycle_id.as_deref().unwrap_or_default(),
        ),
        Read::Reports { cycle_id, .. } => (
            "SELECT data,COALESCE(decision,'') FROM work_reports
             LEFT JOIN work_reviews USING(project_id,item,report_id)
             WHERE project_id=$1 AND item=$2 AND ($3='' OR cycle_id=$3)
             ORDER BY ordinal DESC LIMIT $4 OFFSET $5",
            cycle_id.as_deref().unwrap_or_default(),
        ),
        Read::Blockers { cycle_id, .. } => (
            "SELECT data,COALESCE(resolution,'') FROM work_blockers
             WHERE project_id=$1 AND item=$2 AND ($3='' OR cycle_id=$3)
             ORDER BY seq DESC LIMIT $4 OFFSET $5",
            cycle_id.as_deref().unwrap_or_default(),
        ),
        Read::BlockerAnswers { blocker_id, .. } => (
            "SELECT data,'' FROM work_answers
             WHERE project_id=$1 AND item=$2 AND blocker_id=$3
             ORDER BY seq DESC LIMIT $4 OFFSET $5",
            blocker_id,
        ),
        Read::Dependencies { .. } => (
            "SELECT t.snapshot,'' FROM work_dependencies d
             JOIN tasks t ON d.project_id=t.project_id AND d.target=t.item
             WHERE d.project_id=$1 AND d.item=$2 AND $3=''
             ORDER BY t.item LIMIT $4 OFFSET $5",
            "",
        ),
        Read::Dependents { .. } => (
            "SELECT t.snapshot,'' FROM work_dependencies d
             JOIN tasks t ON d.project_id=t.project_id AND d.item=t.item
             WHERE d.project_id=$1 AND d.target=$2 AND $3=''
             ORDER BY t.item LIMIT $4 OFFSET $5",
            "",
        ),
        Read::Children { .. } => (
            "SELECT snapshot,'' FROM tasks
             WHERE project_id=$1 AND parent=$2 AND $3=''
             ORDER BY archived,position,item LIMIT $4 OFFSET $5",
            "",
        ),
        _ => unreachable!("only stored lists use this query"),
    }
}
