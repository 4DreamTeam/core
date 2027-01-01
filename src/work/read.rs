use super::*;
use crate::{
    pagination::{next, work_page as page},
    params,
};
use sqlx::Row;
mod guards;
mod lists;

const RESPONSE_LIMIT: usize = 524288;

pub(super) fn attention(n: i64) -> Option<Attention> {
    ATTENTION.get(n as usize).copied()
}

fn redact(v: &mut Value, access: &Access) {
    if v["type"] == "knowledge"
        && v["key"]
            .as_str()
            .is_some_and(|k| !access.can(k, Level::Read))
    {
        *v = json!({"type":"unavailable"});
        return;
    }
    match v {
        Value::Array(a) => {
            for x in a {
                redact(x, access)
            }
        }
        Value::Object(m) => {
            for x in m.values_mut() {
                redact(x, access)
            }
        }
        _ => {}
    }
}
fn decode(s: &str, access: &Access) -> Result<Value> {
    let mut v: Value = serde_json::from_str(s)?;
    redact(&mut v, access);
    Ok(v)
}
// A selector describes the object being read. Changing page size or the number
// of recent events does not turn a repeated object into a different one.
impl Read {
    fn selector(&self) -> (std::mem::Discriminant<Self>, Option<&str>) {
        let target = match self {
            Self::Report { report_id } => Some(report_id.as_str()),
            Self::Blocker { blocker_id } | Self::BlockerAnswers { blocker_id, .. } => {
                Some(blocker_id.as_str())
            }
            Self::Activity { cycle_id, .. }
            | Self::Reports { cycle_id, .. }
            | Self::Blockers { cycle_id, .. } => cycle_id.as_deref().filter(|v| !v.is_empty()),
            _ => None,
        };
        (std::mem::discriminant(self), target)
    }
}

struct CardFacts {
    order: i64,
    epic: i64,
    rank: i64,
    graph: GraphFacts,
}

impl CardFacts {
    fn actions(&self, t: &Task<AttentionReason>, write: bool) -> BTreeMap<Action, Availability> {
        Action::ALL
            .into_iter()
            .map(|action| {
                let reasons = self.graph.reasons(t, action, write);
                (
                    action,
                    Availability {
                        allowed: reasons.is_empty(),
                        reasons,
                    },
                )
            })
            .collect()
    }
}

/// Optional host projections. The standalone request schema stays independent.
#[derive(Default, Clone, serde::Serialize)]
pub struct Projection {
    /// Read one task-local sequence instead of a page.
    pub event: Option<i64>,
    /// PostgreSQL activity event names, empty for all.
    pub events: Vec<String>,
    /// Reserved host cursor discriminator.
    pub metadata: bool,
    /// Reserved host cursor discriminator.
    pub summary: bool,
}

impl Engine {
    /// Read task views under current grants. Cards link to live Knowledge.
    /// Full reports expose the saved recordId, version and textVersion, or an
    /// unavailable placeholder. Pass textVersion to Engine::knowledge_revision.
    ///
    /// Send 1–10 distinct selectors. Invalid batches, access failures, storage
    /// errors and oversized responses fail the call. Handle [RowError] per row.
    /// Local cards omit actions here. Embedded cards include current advice.
    ///
    /// ```
    /// # async fn read(engine: &fourdt_core::Engine) -> fourdt_core::Result<()> {
    /// use fourdt_core::work::{Request, Read, WorkView, RowError};
    /// let rows = engine.work_get(vec![
    ///     Request { item: 1, read: None },
    ///     Request { item: 1, read: Some(Read::CurrentReport) },
    /// ]).await?;
    /// for row in rows {
    ///     match row.result {
    ///         Ok(WorkView::Card(c)) => println!("{}", c.card.title),
    ///         Ok(WorkView::Report(r)) => println!("current = {}", r.current),
    ///         Err(RowError::ResourceUnavailable) => continue,
    ///         Err(e) => println!("{} {e:?}", row.item),
    ///         Ok(_) => unreachable!(),
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn work_get(&self, items: Vec<Request>) -> Result<Vec<WorkRow>> {
        self.work_get_with(items, async |_, rows| Ok(rows)).await
    }
    /// Decorate authorized rows in the same read transaction. Core owns commit
    /// and rollback. Use only the supplied connection, without network calls,
    /// nested transactions or explicit transaction control.
    pub async fn work_get_with<T>(
        &self,
        items: Vec<Request>,
        decorate: impl AsyncFnOnce(&mut sqlx::AnyConnection, Vec<WorkRow>) -> Result<T>,
    ) -> Result<T> {
        self.projected_work(items, Vec::new(), decorate).await
    }
    /// Like [Engine::work_get_with], with one projection per request or none.
    /// Nonempty projections require an embedded host. Activity name filters
    /// require PostgreSQL. The same transaction restrictions apply.
    pub async fn projected_work<T>(
        &self,
        items: Vec<Request>,
        options: Vec<Projection>,
        decorate: impl AsyncFnOnce(&mut sqlx::AnyConnection, Vec<WorkRow>) -> Result<T>,
    ) -> Result<T> {
        self.read_tasks(items, options, !self.store.local, decorate)
            .await
    }

    /// Local clients need the same decisions as an embedded host. Keep the
    /// default stdio response compact and preserve the MCP contract.
    #[cfg(feature = "standalone")]
    pub async fn local_tasks(&self, items: Vec<Request>) -> Result<Vec<WorkRow>> {
        self.read_tasks(items, Vec::new(), true, async |_, rows| Ok(rows))
            .await
    }

    async fn read_tasks<T>(
        &self,
        items: Vec<Request>,
        options: Vec<Projection>,
        include_actions: bool,
        decorate: impl AsyncFnOnce(&mut sqlx::AnyConnection, Vec<WorkRow>) -> Result<T>,
    ) -> Result<T> {
        let batch = Batch::prepare(&items, &options, self.store.local)?;
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let write = self
            .policy
            .projection(&mut tx, &self.scope, Permission::Write)
            .await?;
        let views = Views {
            scope: &self.scope,
            access: &access,
            write,
            include_actions,
            extended: !options.is_empty(),
        };
        let mut tasks = batch
            .load(&mut tx, self.scope.project_id(), &access)
            .await?;
        if include_actions {
            guards::load(
                &mut tx,
                self.scope.project_id(),
                &access,
                &items,
                &mut tasks,
            )
            .await?;
        }
        let results = views.render(&mut tx, items, &options, &tasks).await?;
        let results = decorate(&mut tx, results).await?;
        tx.commit().await?;
        Ok(results)
    }
}

struct Batch {
    ids: BTreeSet<i64>,
    link_ids: BTreeSet<i64>,
}

struct Loaded {
    task: Task<AttentionReason>,
    facts: CardFacts,
    generation: i64,
    links: Vec<Link>,
}

struct Link {
    key: String,
    id: String,
}

impl Batch {
    fn prepare(items: &[Request], options: &[Projection], local: bool) -> Result<Self> {
        let extended = !options.is_empty();
        ensure!(
            !extended || (!local && items.len() == options.len()),
            "invalid_projection"
        );
        ensure!((1..=10).contains(&items.len()), "expected_1_to_10_requests");
        let mut selectors = std::collections::HashSet::new();
        let mut ids = BTreeSet::new();
        let mut link_ids = BTreeSet::new();
        let default = Read::Card {
            recent_activity: None,
        };
        for (idx, req) in items.iter().enumerate() {
            ensure!(req.item > 0, "invalid_item");
            let read = req.read.as_ref().unwrap_or(&default);
            ensure!(
                selectors.insert((
                    req.item,
                    read.selector(),
                    options.get(idx).and_then(|o| o.event)
                )),
                "duplicate_work_read"
            );
            ids.insert(req.item);
            if matches!(read, Read::Card { .. } | Read::References { .. }) {
                link_ids.insert(req.item);
            }
        }

        Ok(Self { ids, link_ids })
    }

    async fn load(
        self,
        tx: &mut Tx<'_>,
        p: &str,
        access: &Access,
    ) -> Result<BTreeMap<i64, Loaded>> {
        let Self { ids, link_ids } = self;
        let sql = format!(
            "SELECT t.snapshot,t.attention,COALESCE(o.version,1) AS order_version,
                    w.epic_order,w.generation,
                (SELECT COUNT(*) FROM work_blockers b WHERE b.project_id=t.project_id
                 AND b.item=t.item AND b.resolution IS NULL) AS blockers,
                (SELECT COUNT(*) FROM work_blockers b WHERE b.project_id=t.project_id
                 AND b.item=t.item AND b.resolution IS NULL AND b.dependency IS NOT NULL) AS dependencies,
                (SELECT COUNT(*) FROM tasks c WHERE c.project_id=t.project_id
                 AND c.parent IS NOT NULL AND c.parent=t.item AND c.status NOT IN ('done','cancelled'))
                    AS unfinished_children,
                (SELECT COUNT(*) FROM work_dependencies d
                 JOIN tasks a ON d.project_id=a.project_id AND d.target=a.item
                 WHERE d.project_id=t.project_id AND d.item=t.item AND a.status<>'done') AS unmet
             FROM tasks t JOIN work_state w ON w.project_id=t.project_id
             LEFT JOIN work_orders o ON o.project_id=t.project_id AND o.group_id=COALESCE(t.parent,0)
             WHERE t.project_id=$1 AND t.item IN ({})",
            params(ids.len())
        );

        // Only numbered slots for the requested items vary.
        let mut q = query(sqlx::AssertSqlSafe(sql)).bind(p);
        for id in ids {
            q = q.bind(id);
        }
        let mut tasks = BTreeMap::new();
        for row in q.fetch_all(&mut **tx).await? {
            let task: Task<AttentionReason> = serde_json::from_str(row.try_get("snapshot")?)?;
            let facts = CardFacts {
                rank: row.try_get("attention")?,
                order: row.try_get("order_version")?,
                epic: row.try_get("epic_order")?,
                graph: GraphFacts {
                    blockers: row.try_get("blockers")?,
                    dependencies: row.try_get("dependencies")?,
                    unfinished_children: row.try_get("unfinished_children")?,
                    unmet: row.try_get("unmet")?,
                    ..Default::default()
                },
            };
            tasks.insert(
                task.item,
                Loaded {
                    task,
                    facts,
                    generation: row.try_get("generation")?,
                    links: vec![],
                },
            );
        }
        if !link_ids.is_empty() {
            let sql = format!(
                "SELECT item,doc_key,relation_id FROM links JOIN knowledge USING(project_id,doc_key)
                 WHERE project_id=$1 AND active=1 AND archived=0 AND item IN ({})
                 ORDER BY item,doc_key", params(link_ids.len()));
            // Only numbered slots for the link subset vary.
            let mut q = query_as::<_, (i64, String, String)>(sqlx::AssertSqlSafe(sql)).bind(p);
            for id in link_ids {
                q = q.bind(id);
            }
            for (item, key, id) in q.fetch_all(&mut **tx).await? {
                if access.can(&key, Level::Read)
                    && let Some(task) = tasks.get_mut(&item)
                {
                    task.links.push(Link { key, id });
                }
            }
        }
        Ok(tasks)
    }
}

struct Views<'a> {
    scope: &'a ExecutionContext,
    access: &'a Access,
    write: bool,
    include_actions: bool,
    extended: bool,
}

type Selection = std::result::Result<WorkView, RowError>;

impl Views<'_> {
    async fn render(
        &self,
        tx: &mut Tx<'_>,
        items: Vec<Request>,
        options: &[Projection],
        tasks: &BTreeMap<i64, Loaded>,
    ) -> Result<Vec<WorkRow>> {
        let plain = Projection::default();
        let mut results = Vec::with_capacity(items.len());
        let mut size = 0;
        for (idx, req) in items.into_iter().enumerate() {
            let Some(loaded) = tasks.get(&req.item) else {
                results.push(WorkRow {
                    item: req.item,
                    result: Err(RowError::ResourceUnavailable),
                });
                continue;
            };
            let option = options.get(idx).unwrap_or(&plain);
            let read = req.read.unwrap_or(Read::Card {
                recent_activity: None,
            });
            let row = match &read {
                Read::Card { recent_activity } => {
                    if recent_activity.is_some_and(|n| !(1..=10).contains(&n)) {
                        results.push(WorkRow {
                            item: req.item,
                            result: Err(RowError::InvalidActivityLimit),
                        });
                        continue;
                    }
                    Ok(self.card(tx, loaded, *recent_activity).await?)
                }
                Read::Plan => Ok(WorkView::Plan(Box::new(TaskPlan::new(
                    &loaded.task,
                    loaded.facts.order,
                    loaded.facts.epic,
                )?))),
                Read::CurrentReport => self.report(tx, &loaded.task, loaded.report_id()).await?,
                Read::Report { report_id } => {
                    self.report(tx, &loaded.task, Some(report_id)).await?
                }
                Read::Blocker { blocker_id } => self.blocker(tx, req.item, blocker_id).await?,
                _ if option.event.is_some() => {
                    // Direct host event reads bypass the list byte counter.
                    results.push(WorkRow {
                        item: req.item,
                        result: self.event(tx, req.item, option.event.unwrap()).await?,
                    });
                    continue;
                }
                _ => match self.list(tx, loaded, &read, option, size).await? {
                    Ok(row) => Ok(row),
                    Err(code) => {
                        results.push(WorkRow {
                            item: req.item,
                            result: Err(code),
                        });
                        continue;
                    }
                },
            };
            let row = WorkRow {
                item: req.item,
                result: row,
            };
            size += serde_json::to_vec(&row)?.len();
            ensure!(size <= RESPONSE_LIMIT, "response_too_large");
            results.push(row);
        }
        Ok(results)
    }

    async fn card(
        &self,
        tx: &mut Tx<'_>,
        loaded: &Loaded,
        recent: Option<usize>,
    ) -> Result<WorkView> {
        let Loaded {
            task: t,
            facts,
            links,
            ..
        } = loaded;
        let card = Card {
            item: t.item,
            title: t.title.clone(),
            version: t.version,
            status: Status::parse(&t.status)?,
            basis_version: t.basis_version,
            outcome_version: t.outcome_version,
            cycle_id: t.cycle_id.clone(),
            result: result::task_result(t)?,
            requires_review: t.requires_review,
            order_version: facts.order,
            open_blockers: facts.graph.blockers,
            knowledge: links.iter().take(10).map(|l| l.key.clone()).collect(),
            is_epic: t.is_epic,
            epic_order_version: t.is_epic.then_some(facts.epic),
            labels: t.labels.clone(),
            attention: t.attention.clone(),
            primary_attention: if t.attention.is_empty() {
                None
            } else {
                attention(facts.rank)
            },
            criteria_count: t.acceptance_criteria.len(),
            expected_outcome: t
                .expected_outcome
                .as_ref()
                .map(|s| s.chars().take(500).collect()),
            outcome_truncated: t
                .expected_outcome
                .as_ref()
                .is_some_and(|s| s.chars().nth(500).is_some()),
            parent: t.parent,
            priority: t.priority,
            planned_start_date: t.planned_start_date.clone(),
            planned_duration_hours: t.planned_duration_hours,
            assignee_user_id: t.assignee_user_id.clone(),
            resume_stage: t.resume_stage.as_deref().map(Status::parse).transpose()?,
            archived_at: t.archived_at,
            next_step: facts.graph.next_step(t, self.write),
            actions: self.include_actions.then(|| facts.actions(t, self.write)),
            knowledge_truncated: links.len() > 10,
        };
        let activity = if let Some(n) = recent {
            let events: Vec<String> = query_scalar(
                "SELECT event
                 FROM activity
                 WHERE project_id=$1 AND item=$2 ORDER BY seq DESC LIMIT $3",
            )
            .bind(self.scope.project_id())
            .bind(t.item)
            .bind(n as i64)
            .fetch_all(&mut **tx)
            .await?;
            Some(
                events
                    .iter()
                    .map(|x| Stored::parse(decode(x, self.access)?))
                    .collect::<Result<_>>()?,
            )
        } else {
            None
        };
        Ok(WorkView::Card(Box::new(CardView {
            card,
            activity,
            knowledge_count: self.extended.then_some(links.len()),
        })))
    }

    async fn report(
        &self,
        tx: &mut Tx<'_>,
        task: &Task<AttentionReason>,
        rid: Option<&str>,
    ) -> Result<Selection> {
        let record: Option<(String, String)> = query_as(
            "SELECT data,COALESCE(decision,'') FROM work_reports
             LEFT JOIN work_reviews USING(project_id,item,report_id)
             WHERE project_id=$1 AND item=$2 AND report_id=$3",
        )
        .bind(self.scope.project_id())
        .bind(task.item)
        .bind(rid)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((data, decision)) = record else {
            return Ok(Err(RowError::ResourceUnavailable));
        };
        Ok(Ok(WorkView::Report(decode_report(
            &data,
            &decision,
            self.access,
            task,
        )?)))
    }

    async fn blocker(&self, tx: &mut Tx<'_>, item: i64, id: &str) -> Result<Selection> {
        let record: Option<(String, String)> = query_as(
            "SELECT data,COALESCE(resolution,'') FROM work_blockers
             WHERE project_id=$1 AND item=$2 AND blocker_id=$3",
        )
        .bind(self.scope.project_id())
        .bind(item)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((data, resolution)) = record else {
            return Ok(Err(RowError::ResourceUnavailable));
        };
        Ok(Ok(WorkView::Blocker(decode_blocker(
            &data,
            &resolution,
            self.access,
        )?)))
    }

    async fn event(&self, tx: &mut Tx<'_>, item: i64, seq: i64) -> Result<Selection> {
        let event: Option<String> =
            query_scalar("SELECT event FROM activity WHERE project_id=$1 AND item=$2 AND seq=$3")
                .bind(self.scope.project_id())
                .bind(item)
                .bind(seq)
                .fetch_optional(&mut **tx)
                .await?;
        match event {
            Some(s) => Ok(Ok(WorkView::Event(Stored::parse(decode(
                &s,
                self.access,
            )?)?))),
            None => Ok(Err(RowError::ResourceUnavailable)),
        }
    }
}

impl Loaded {
    fn report_id(&self) -> Option<&str> {
        self.task.result.as_ref()?.report_id.as_deref()
    }
}
fn optional(s: &str, access: &Access) -> Result<Value> {
    if s.is_empty() {
        Ok(Value::Null)
    } else {
        decode(s, access)
    }
}

fn decode_blocker(data: &str, resolution: &str, access: &Access) -> Result<Stored<BlockerRecord>> {
    let mut blocker = decode(data, access)?;
    blocker["resolution"] = optional(resolution, access)?;
    Stored::parse(blocker)
}
fn decode_report(
    data: &str,
    decision: &str,
    access: &Access,
    task: &Task<AttentionReason>,
) -> Result<Stored<SavedReport>> {
    let mut report = decode(data, access)?;
    report["review"] = optional(decision, access)?;
    report["current"] = json!(task.is_current(report["reportId"].as_str()));
    Stored::parse(report)
}
