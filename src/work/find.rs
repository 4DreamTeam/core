use super::*;
use crate::pagination::{next, work_page as page};
use sqlx::{Arguments, any::AnyArguments};

/// Indexed task field, in the order used to select snippets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchField {
    /// Task title.
    Title,
    /// Labels joined with spaces.
    Labels,
    /// Expected outcome.
    ExpectedOutcome,
    /// Task description.
    Description,
    /// Criteria joined with newlines.
    AcceptanceCriteria,
}

/// First matching field of a literal Work query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiteralMatch {
    /// Field containing the substring.
    pub field: SearchField,
    /// Up to 200 Unicode scalar values from the trimmed field.
    pub text: String,
}

/// Compact task identity and planning information.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    /// Project-local task number.
    pub item: i64,
    /// Current title.
    pub title: String,
    /// Parent number, absent at the root.
    pub parent: Option<i64>,
    /// Current lifecycle state.
    pub status: Status,
    /// Task version for optimistic updates.
    pub version: i64,
    /// Assigned priority, absent if unset.
    pub priority: Option<Priority>,
    /// Labels in stored order.
    pub labels: Vec<String>,
    /// Calendar date (YYYY-MM-DD), absent for unscheduled tasks.
    pub planned_start_date: Option<String>,
    /// Duration in hours, absent for unscheduled tasks.
    pub planned_duration_hours: Option<i64>,
    /// Whether the task is an epic.
    pub is_epic: bool,
}

impl TaskSummary {
    pub(super) fn from_task<R>(t: Task<R>) -> Result<Self> {
        Ok(Self {
            item: t.item,
            title: t.title,
            parent: t.parent,
            status: Status::parse(&t.status)?,
            version: t.version,
            priority: t.priority,
            labels: t.labels,
            planned_start_date: t.planned_start_date,
            planned_duration_hours: t.planned_duration_hours,
            is_epic: t.is_epic,
        })
    }
}

/// One task selected by [Engine::work_find].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItem {
    /// Compact task details.
    #[serde(flatten)]
    pub task: TaskSummary,
    /// User ID, absent for unassigned tasks.
    pub assignee_user_id: Option<String>,
    /// All reasons in display order, empty when none apply.
    pub attention: Vec<AttentionReason>,
    /// Highest-priority reason, absent when none apply.
    pub primary_attention: Option<Attention>,
    /// Present only for a literal query.
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub matched: Option<LiteralMatch>,
}

/// Filtered Work page and order versions from the same snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkList {
    /// Tasks in the requested order.
    pub items: Vec<WorkItem>,
    /// Opaque continuation, absent on the last or empty page.
    pub next_cursor: Option<String>,
    /// Sibling order version, absent without a parent filter.
    pub order_version: Option<i64>,
    /// Project-wide epic order version.
    pub epic_order_version: i64,
}

// SQLx Any needs numbered placeholders that work with both drivers.
fn bind<'q, T>(args: &mut AnyArguments, value: T) -> Result<String>
where
    T: sqlx::Encode<'q, sqlx::Any> + sqlx::Type<sqlx::Any>,
{
    args.add(value)
        .map_err(|_| crate::Error::from_code("storage_error"))?;
    Ok(format!("${}", args.len()))
}

#[derive(Clone, Copy)]
struct Period {
    from: Date,
    // None is the exclusive boundary 10000-01-01, beyond Date::MAX.
    to: Option<Date>,
}

impl Period {
    fn overlaps(self, start: Date, hours: i64) -> bool {
        // Civil days are exactly 24 hours. Never add an unbounded duration to a date.
        self.to.is_none_or(|to| start < to) && hours > start.duration_until(self.from).as_hours()
    }
}

struct Filters<'a> {
    request: &'a Find,
    needle: Option<String>,
    bucket: Option<&'a str>,
    period: Option<Period>,
}

impl<'a> Filters<'a> {
    fn prepare(f: &'a mut Find) -> Result<Self> {
        let needle = f.query.as_deref().map(normalized);
        ensure!(
            needle.as_ref().is_none_or(|q| valid_text(q, 512)),
            "invalid_query"
        );
        ensure!(f.parent.flatten().is_none_or(|n| n > 0), "invalid_parent");
        ensure!(
            f.sort != Sort::Manual || f.parent.is_some(),
            "parent_required"
        );
        ensure!(
            f.statuses.as_ref().is_none_or(|s| s.len() <= 6
                && s.iter().collect::<BTreeSet<_>>().len() == s.len()
                && s.iter().all(|x| Status::parse(x).is_ok())),
            "invalid_status"
        );
        ensure!(
            f.priorities
                .as_ref()
                .is_none_or(|v| v.len() <= 4 && v.iter().collect::<BTreeSet<_>>().len() == v.len()),
            "invalid_priorities"
        );
        ensure!(
            f.labels.as_ref().is_none_or(|v| v.len() <= 50
                && v.iter()
                    .all(|s| valid_text(s, 256) && s.chars().count() <= 64)
                && v.iter().collect::<BTreeSet<_>>().len() == v.len()),
            "invalid_labels"
        );
        f.priorities = f.priorities.take().filter(|v| !v.is_empty());
        f.statuses = f.statuses.take().filter(|v| !v.is_empty());
        let mut bucket = None;
        let mut period = None;
        match &f.schedule {
            Some(Schedule::Period { from, to, .. }) => {
                let from = date(from)?;
                let to = if to == "10000-01-01" {
                    None
                } else {
                    Some(date(to)?)
                };
                ensure!(to.is_none_or(|end| from < end), "invalid_period");
                period = Some(Period { from, to });
            }
            Some(Schedule::Epics { month }) => {
                if let Some(m) = month {
                    date(&format!("{m}-01"))?;
                }
                ensure!(f.sort == Sort::UpdatedDesc, "invalid_epic_sort");
                bucket = Some(month.as_deref().unwrap_or("-"));
            }
            _ => {}
        }
        Ok(Self {
            request: f,
            needle,
            bucket,
            period,
        })
    }

    fn candidates(
        &self,
        engine: &Engine,
        start: usize,
        n: usize,
    ) -> Result<(String, AnyArguments, bool)> {
        let f = self.request;
        let needle = &self.needle;
        let bucket = self.bucket;
        let period = self.period;
        let sort = if bucket.is_some() {
            "epic_position,item"
        } else {
            match f.sort {
                Sort::UpdatedDesc => "updated_us DESC,item DESC",
                Sort::ActivityDesc => "last_activity DESC,item DESC",
                Sort::Manual => "position,item",
                Sort::CreatedDesc => "item DESC",
                Sort::PriorityDesc => "priority DESC,item DESC",
            }
        };
        // Only static predicates and numbered placeholders are interpolated.
        // SQLite can walk the update index backwards and fault in a page
        // per row for a cold substring miss. Read the local table sequentially
        // when there is no selective predicate. Keep embedded projects scoped
        // by their project index and PostgreSQL free to choose its own plan.
        let broad_literal = engine.store.local
            && !engine.store.pg
            && needle.is_some()
            && f.parent.is_none()
            && bucket.is_none()
            && f.statuses.is_none()
            && f.priorities.is_none()
            && !f.archived;
        let source = if broad_literal {
            "tasks NOT INDEXED"
        } else {
            "tasks"
        };
        let mut args = AnyArguments::default();
        let project = bind(&mut args, engine.scope.project_id())?;
        let archived = bind(&mut args, i64::from(f.archived))?;
        let mut sql = format!(
            "SELECT snapshot,attention FROM {source} WHERE project_id={project} AND archived={archived}"
        );
        match &f.assignee_user_id {
            Some(Some(id)) => {
                ensure!(uuid::Uuid::parse_str(id).is_ok(), "invalid_assignee");
                sql.push_str(&format!(" AND assignee={}", bind(&mut args, id)?));
            }
            Some(None) => sql.push_str(" AND assignee IS NULL"),
            None => {}
        }
        match f.parent {
            Some(Some(id)) => sql.push_str(&format!(" AND parent={}", bind(&mut args, id)?)),
            Some(None) => sql.push_str(" AND parent IS NULL"),
            None => {}
        }
        if let Some(bucket) = bucket {
            sql.push_str(&format!(" AND epic_bucket={}", bind(&mut args, bucket)?));
        }
        if let Some(statuses) = &f.statuses {
            let slots = statuses
                .iter()
                .map(|s| bind(&mut args, s))
                .collect::<Result<Vec<_>>>()?;
            sql.push_str(&format!(" AND status IN ({})", slots.join(",")));
        }
        if let Some(priorities) = &f.priorities {
            let slots = priorities
                .iter()
                .map(|v| bind(&mut args, *v as i64))
                .collect::<Result<Vec<_>>>()?;
            sql.push_str(&format!(" AND priority IN ({})", slots.join(",")));
        }
        if let Some(q) = needle {
            let function = if engine.store.pg { "strpos" } else { "instr" };
            sql.push_str(&format!(
                " AND {function}(search_text,{})>0",
                bind(&mut args, q)?
            ));
        }
        sql.push_str(&format!(" ORDER BY {sort}"));
        // Only a newline can match across two normalized fields.
        let filter = needle.as_ref().is_some_and(|q| q.contains('\n'))
            || f.labels.is_some()
            || period.is_some()
            || matches!(f.schedule, Some(Schedule::Unscheduled { .. }));
        if !filter {
            let limit = bind(&mut args, (n + 1) as i64)?;
            let offset = bind(&mut args, start as i64)?;
            sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
        }
        Ok((sql, args, filter))
    }

    fn project(&self, mut t: Task<AttentionReason>, rank: i64) -> Result<Option<WorkItem>> {
        let f = self.request;
        let period = self.period;
        let needle = &self.needle;
        if f.labels.as_ref().is_some_and(|v| {
            !v.iter()
                .all(|l| t.labels.iter().any(|x| normalized(x) == normalized(l)))
        }) {
            return Ok(None);
        }
        if let Some(Schedule::Period { epics_only, .. } | Schedule::Unscheduled { epics_only }) =
            &f.schedule
        {
            if *epics_only && !t.is_epic {
                return Ok(None);
            }
            match (&t.planned_start_date, t.planned_duration_hours, period) {
                (Some(s), Some(hours), Some(period)) => {
                    if !period.overlaps(date(s)?, hours) {
                        return Ok(None);
                    }
                }
                (Some(_), Some(_), None) | (_, _, Some(_)) => return Ok(None),
                _ => {}
            }
        }
        let matched = if let Some(q) = needle {
            let Some(found) = t.search_fields().into_iter().find_map(|field| {
                let folded = normalized(&field.text);
                let pos = folded.find(q)?;
                let from = folded[..pos].chars().count().saturating_sub(60);
                Some(LiteralMatch {
                    field: field.name,
                    text: field.text.trim().chars().skip(from).take(200).collect(),
                })
            }) else {
                return Ok(None);
            };
            Some(found)
        } else {
            None
        };
        Ok(Some(WorkItem {
            assignee_user_id: t.assignee_user_id.take(),
            attention: std::mem::take(&mut t.attention),
            primary_attention: read::attention(rank),
            task: TaskSummary::from_task(t)?,
            matched,
        }))
    }
}

impl Engine {
    /// List project tasks with read permission in any feature profile.
    /// `parent` selects all levels (None), roots (Some(None)) or direct
    /// children (Some(Some(item))). Manual sort requires a parent filter.
    /// Invalid filters fail validation. Restart on `invalid_cursor` after a Work change.
    ///
    /// ```no_run
    /// # async fn example(engine: &fourdt_core::Engine) -> fourdt_core::Result<()> {
    /// use fourdt_core::work::{Find, Sort};
    /// let roots = engine.work_find(Find {
    ///     parent: Some(None), sort: Sort::Manual, ..Default::default()
    /// }).await?;
    /// for row in roots.items {
    ///     println!("#{} {}", row.task.item, row.task.title);
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn work_find(&self, mut f: Find) -> Result<WorkList> {
        let after = f.after.take();
        let filters = Filters::prepare(&mut f)?;
        let f = filters.request;
        let mut tx = self.begin(Permission::Read).await?;
        let p = self.scope.project_id();
        let actor = self.scope.actor_id();
        let (generation, epic): (i64, i64) =
            query_as("SELECT generation,epic_order FROM work_state WHERE project_id=$1")
                .bind(p)
                .fetch_one(&mut *tx)
                .await?;
        let access = Access::All;
        let order = if let Some(parent) = f.parent {
            Some(
                Work {
                    tx: &mut tx,
                    p,
                    actor,
                    access: &access,
                    at: 0,
                    report_hash: None,
                }
                .order(parent)
                .await?,
            )
        } else {
            None
        };

        let (start, n, tag) = page(
            &mut tx,
            &self.scope,
            &access,
            ("work_find", generation, &f),
            after.as_deref(),
            f.limit,
        )
        .await?;

        let (sql, args, filter) = filters.candidates(self, start, n)?;
        // candidates uses fixed predicates, sources and sort orders. bind supplies only slot numbers.
        let stmt = sqlx::query_as_with::<_, (String, i64), _>(sqlx::AssertSqlSafe(sql), args);
        let mut matched = if filter { 0 } else { start };
        let mut items = Vec::new();
        use futures_util::TryStreamExt;
        let mut rows = stmt.fetch(&mut *tx);
        while let Some((s, rank)) = rows.try_next().await? {
            let t: Task<AttentionReason> = serde_json::from_str(&s)?;
            let Some(row) = filters.project(t, rank)? else {
                continue;
            };
            matched += 1;
            if matched <= start {
                continue;
            }
            if matched > start + n {
                break;
            }
            items.push(row);
        }
        drop(rows);
        tx.commit().await?;
        Ok(WorkList {
            items,
            next_cursor: next(&tag, start + n, matched)?,
            order_version: order,
            epic_order_version: epic,
        })
    }
}

#[test]
fn calendar_overlap() {
    let feb = Period {
        from: date("2026-02-01").unwrap(),
        to: Some(date("2026-03-01").unwrap()),
    };
    for (day, hours, expected) in [
        ("2026-01-31", 24, false),
        ("2026-01-31", 25, true),
        ("2025-02-01", 365 * 24, false),
        ("2025-02-01", 365 * 24 + 1, true),
        ("2026-02-28", 1, true),
        ("2026-03-01", 1, false),
    ] {
        assert_eq!(
            feb.overlaps(date(day).unwrap(), hours),
            expected,
            "{day} {hours}"
        );
    }
    let last = Period {
        from: Date::MAX,
        to: None,
    };
    assert!(last.overlaps(Date::MAX, 1));
    assert!(last.overlaps(date("0001-01-01").unwrap(), 9_007_199_254_740_991));
}
