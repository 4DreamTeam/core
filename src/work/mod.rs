//! Work operations run inside Engine's project-scoped transaction.
mod execution;
pub(crate) use execution::attention;
mod find;
pub use find::{LiteralMatch, SearchField, TaskSummary, WorkItem, WorkList};
pub(crate) mod integrity;
mod plan;
mod read;
mod rules;
use rules::GraphFacts;
pub use rules::{Action, Denial};
mod result;
pub use result::*;
mod types;
use crate::Result;
use crate::{
    Engine, ExecutionContext, Permission, RelationChange, TaskChange, Tx, WorkChange,
    knowledge::{Access, Level},
    search::{Field, normalized},
    time::millis,
    valid_key, valid_text,
};
use jiff::civil::Date;
pub use read::Projection;
mod resume;
pub(crate) use resume::resume;
pub use resume::{Attention, AttentionReason, Status, TaskPreview, WorkSummary};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{query, query_as, query_scalar};
use std::collections::{BTreeMap, BTreeSet};
pub use types::*;
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn text(s: &str) -> Result<()> {
    ensure!(
        valid_text(s, 65536) && serde_json::to_vec(s)?.len() <= 120000,
        "invalid_text"
    );
    Ok(())
}
fn date(s: &str) -> Result<Date> {
    let d = s
        .parse::<Date>()
        .map_err(|_| crate::Error::from_code("invalid_date"))?;
    ensure!(
        s.len() == 10 && d.to_string() == s && d.year() > 0,
        "invalid_date"
    );
    Ok(d)
}
const ATTENTION: [Attention; 5] = [
    Attention::InputRequired,
    Attention::DependencyCancelled,
    Attention::ReviewPending,
    Attention::BlockersCleared,
    Attention::ReportOutdated,
];
impl<R> Task<R> {
    // Field order also decides which fragment wins a literal match.
    pub(crate) fn search_fields(&self) -> [Field<'_, SearchField>; 5] {
        [
            Field::new(SearchField::Title, self.title.as_str(), 6),
            Field::new(SearchField::Labels, self.labels.join(" "), 5),
            Field::new(
                SearchField::ExpectedOutcome,
                self.expected_outcome.as_deref().unwrap_or_default(),
                3,
            ),
            Field::new(
                SearchField::Description,
                self.description.as_deref().unwrap_or_default(),
                1,
            ),
            Field::new(
                SearchField::AcceptanceCriteria,
                self.acceptance_criteria.join("\n"),
                1,
            ),
        ]
    }
}
impl<R> Task<R> {
    fn closed(&self) -> bool {
        rules::closed(&self.status)
    }
}
impl Task {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            valid_text(&self.title, 800)
                && self.title.chars().count() <= 200
                && !self.title.contains(['\r', '\n']),
            "invalid_title"
        );
        for s in [&self.description, &self.expected_outcome]
            .into_iter()
            .flatten()
        {
            text(s)?;
        }
        ensure!(
            serde_json::to_vec(&self.acceptance_criteria)?.len() <= 140000
                && self.acceptance_criteria.len() <= 100
                && self.acceptance_criteria.iter().all(|s| valid_text(s, 4096))
                && self
                    .acceptance_criteria
                    .iter()
                    .map(String::len)
                    .sum::<usize>()
                    <= 65536,
            "invalid_criteria"
        );
        ensure!(
            self.labels.len() <= 50
                && self
                    .labels
                    .iter()
                    .all(|s| valid_text(s, 256) && s.chars().count() <= 64)
                && self
                    .labels
                    .iter()
                    .map(|s| normalized(s))
                    .collect::<BTreeSet<_>>()
                    .len()
                    == self.labels.len(),
            "invalid_labels"
        );
        if let Some(s) = &self.planned_start_date {
            date(s)?;
        }
        ensure!(
            self.planned_duration_hours
                .is_none_or(|x| (1..=9007199254740991).contains(&x)),
            "invalid_duration"
        );
        Ok(())
    }
    pub(crate) fn bucket(&self) -> &str {
        if !self.is_epic {
            ""
        } else {
            self.planned_start_date.as_deref().map_or("-", |s| &s[..7])
        }
    }
    fn invalidate(&mut self) {
        self.basis_version += 1;
        self.outcome_version += 1;
        if let Some(r) = &mut self.result {
            r.report_current = Some(false);
            if r.state == "in_review" {
                r.state = "reported".into();
            }
        }
        if self.status == "review" {
            self.status = "in_progress".into();
        }
        if self.status == "blocked" {
            self.resume_stage = Some("in_progress".into())
        }
    }
    fn block(&mut self) {
        if self.status != "blocked" {
            self.resume_stage = Some(
                if self.status == "review" {
                    "review"
                } else {
                    "in_progress"
                }
                .into(),
            );
            self.status = "blocked".into();
        }
    }
    fn response(&self, changed: bool) -> Result<TaskChange> {
        Ok(TaskChange {
            item: self.item,
            version: self.version,
            basis_version: self.basis_version,
            outcome_version: self.outcome_version,
            status: Status::parse(&self.status)?,
            cycle_id: self.cycle_id.clone(),
            result: task_result(self)?,
            changed,
        })
    }
}
struct Work<'a, 'b> {
    tx: &'a mut Tx<'b>,
    p: &'a str,
    actor: &'a str,
    access: &'a Access,
    at: i64,
    report_hash: Option<String>,
}
impl Mutation {
    pub(crate) fn task_target(&self) -> Option<(i64, Option<i64>)> {
        use Mutation::*;
        Some(match self {
            Create(_) | Relation(_) => return None,
            Plan {
                item: i,
                expected_version: v,
                ..
            }
            | Execute {
                item: i,
                expected_version: v,
                ..
            }
            | Blocker {
                item: i,
                expected_version: v,
                ..
            }
            | Archive {
                item: i,
                expected_version: v,
                ..
            } => (*i, Some(*v)),
            Activity {
                item: i,
                action:
                    types::Activity::Progress {
                        expected_version, ..
                    },
            } => (*i, Some(*expected_version)),
            Activity { item: i, .. } => (*i, None),
        })
    }

    pub(crate) fn requirements(&self, access: &mut crate::Requirements) {
        let materials = match self {
            Self::Relation(Relation::Add {
                to: Target::Knowledge { key },
                ..
            }) => return access.need(key, Level::Read),
            Self::Execute {
                action:
                    Execute::Report {
                        report: Report { materials, .. },
                    }
                    | Execute::Submit {
                        report: Submission::New { materials, .. },
                    },
                ..
            }
            | Self::Activity {
                action: Activity::Comment { materials, .. } | Activity::Progress { materials, .. },
                ..
            } => materials,
            _ => return,
        };
        for m in materials {
            if let Material::Knowledge { key, .. } = m {
                access.need(key, Level::Read);
            }
        }
    }
}
pub(crate) async fn apply(
    tx: &mut Tx<'_>,
    s: &ExecutionContext,
    cmd: Mutation,
    access: &Access,
    effects: &mut crate::Effects,
) -> Result<WorkChange> {
    let p = s.project_id();
    let mut w = Work {
        tx,
        p,
        actor: s.actor_id(),
        access,
        at: millis()?,
        report_hash: None,
    };
    let result = w.change(cmd, effects).await?;
    if result.changed() {
        query("UPDATE work_state SET generation=generation+1 WHERE project_id=$1")
            .bind(p)
            .execute(&mut **tx)
            .await?;
    }
    Ok(result)
}
impl Work<'_, '_> {
    async fn load(&mut self, i: i64) -> Result<Task> {
        let row: Option<String> =
            query_scalar("SELECT snapshot FROM tasks WHERE project_id=$1 AND item=$2")
                .bind(self.p)
                .bind(i)
                .fetch_optional(&mut **self.tx)
                .await?;
        Ok(serde_json::from_str(&row.ok_or_else(|| {
            crate::Error::from_code("resource_unavailable")
        })?)?)
    }
    async fn event(&mut self, t: &Task, kind: &str, details: Value) -> Result<()> {
        // Never reuse a sequence number after losing the tail of the log.
        let seq: i64 = query_scalar(
            "UPDATE tasks SET last_seq=last_seq+1,last_activity=$3
             WHERE project_id=$1 AND item=$2 AND last_seq=(
             SELECT COALESCE(MAX(seq),0) FROM activity WHERE project_id=$1 AND item=$2
             ) RETURNING last_seq",
        )
        .bind(self.p)
        .bind(t.item)
        .bind(self.at * 1000)
        .fetch_optional(&mut **self.tx)
        .await?
        .ok_or_else(|| crate::Error::from_code("incomplete_task_history"))?;
        let event_id = id();
        let event = json!({
            "event":kind,"id":event_id,"seq":seq,"at":self.at,
            "cycleId":t.cycle_id,"actorId":self.actor,"version":t.version,
            "basisVersion":t.basis_version,"outcomeVersion":t.outcome_version,"details":details
        });
        query(
            "INSERT INTO activity(project_id,item,seq,cycle_id,event,event_id,at_us,
             task_version,actor_id,report_hash) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(self.p)
        .bind(t.item)
        .bind(seq)
        .bind(&t.cycle_id)
        .bind(event.to_string())
        .bind(event_id)
        .bind(self.at * 1000)
        .bind(t.version)
        .bind(self.actor)
        .bind(self.report_hash.take())
        .execute(&mut **self.tx)
        .await?;
        Ok(())
    }
    async fn open_cycle(&mut self, t: &Task, reason: Option<&str>) -> Result<()> {
        query(
            "INSERT INTO work_cycles(project_id,item,cycle_id,actor_id,opened_us,reason)
             VALUES($1,$2,$3,$4,$5,$6)",
        )
        .bind(self.p)
        .bind(t.item)
        .bind(&t.cycle_id)
        .bind(self.actor)
        .bind(self.at * 1000)
        .bind(reason)
        .execute(&mut **self.tx)
        .await?;
        Ok(())
    }
    async fn save(&mut self, t: &mut Task, kind: &str, details: Value) -> Result<()> {
        t.version += 1;
        t.updated_at = self.at;
        if matches!(kind, "created" | "updated" | "assignee_changed") {
            crate::search::index_task(self.tx, self.p, t).await?;
        }
        let attention = attention(self.tx, self.p, t).await?;
        query(
            "UPDATE tasks
             SET title=$1,status=$2,parent=$3,archived=$4,priority=$5,attention=$6,version=$7,
             snapshot=$8,updated_at=$9,assignee=$12,updated_us=$13
             WHERE project_id=$10 AND item=$11",
        )
        .bind(&t.title)
        .bind(&t.status)
        .bind(t.parent)
        .bind(i64::from(t.archived_at.is_some()))
        .bind(t.priority.map_or(0, |x| x as i64))
        .bind(attention)
        .bind(t.version)
        .bind(serde_json::to_string(t)?)
        .bind(self.at)
        .bind(self.p)
        .bind(t.item)
        .bind(&t.assignee_user_id)
        .bind(t.updated_at * 1000)
        .execute(&mut **self.tx)
        .await?;
        self.event(t, kind, details).await
    }
    async fn change(&mut self, cmd: Mutation, effects: &mut crate::Effects) -> Result<WorkChange> {
        use Mutation::*;
        match cmd {
            Create(c) => return self.create(c, effects).await,
            Relation(ref r) => return self.relate(r, effects).await.map(WorkChange::Relation),
            _ => (),
        }
        let (i, v) = cmd.task_target().expect("existing task command");
        let mut t = self.load(i).await?;
        if let Some(expected) = v {
            crate::error::expect_version(crate::error::VersionTarget::Task, t.version, expected)?;
        }
        ensure!(
            !t.archived() || matches!(cmd, Archive { .. }),
            "task_archived"
        );
        let before = t.outcome_version;
        let mut created = None;
        let outcome: fn(TaskChange) -> WorkChange;
        let (kind, details) = match cmd {
            Plan { action, .. } => return self.plan(t, action).await.map(WorkChange::Plan),
            Archive { action: a, .. } => return self.archive(t, a).await,
            Execute { action, .. } => {
                outcome = WorkChange::Execute;
                self.execute(&mut t, action, &mut effects.requirements)
                    .await?
            }
            Blocker { action, .. } => {
                outcome = WorkChange::Blocker;
                self.blocker(&mut t, action, &mut created).await?
            }
            Activity { action: a, .. } => {
                outcome = WorkChange::Activity;
                match &a {
                    types::Activity::Comment { body, materials } => {
                        text(body)?;
                        self.materials(materials).await?;
                        self.event(&t, "comment", json!(a)).await?;
                        return t.response(true).map(WorkChange::Activity);
                    }
                    types::Activity::Progress {
                        summary,
                        next_step,
                        materials,
                        ..
                    } => {
                        ensure!(!t.closed(), "task_closed");
                        text(summary)?;
                        if let Some(s) = next_step {
                            text(s)?;
                        }
                        self.materials(materials).await?;
                    }
                }
                ("progress", json!(a))
            }
            _ => unreachable!(),
        };
        self.save(&mut t, kind, details).await?;
        if before != t.outcome_version {
            self.propagate(i, []).await?;
        }
        let task = t.response(true)?;
        Ok(match created {
            Some(blocker_id) => WorkChange::BlockerCreated { task, blocker_id },
            None => outcome(task),
        })
    }
    async fn relate(
        &mut self,
        r: &Relation,
        effects: &mut crate::Effects,
    ) -> Result<RelationChange> {
        let (i, key, rid, add) = match r {
            Relation::Add {
                from: Source::Work { item },
                to: Target::Knowledge { key },
                ..
            } => {
                self.knowledge(key).await?;
                (*item, key.clone(), id(), true)
            }
            Relation::Remove { relation_id } => {
                let (i,key):(i64,String)=query_as(
                    "SELECT item,doc_key FROM links WHERE project_id=$1 AND relation_id=$2 AND active=1",
                ).bind(self.p).bind(relation_id).fetch_optional(&mut **self.tx).await?.ok_or_else(||crate::Error::from_code("resource_unavailable"))?;
                self.access.need(&key, Level::Read)?;
                effects.requirements.need(&key, Level::Read);
                (i, key, relation_id.clone(), false)
            }
        };
        let t = self.load(i).await?;
        ensure!(t.archived_at.is_none(), "task_archived");
        if add {
            let existing: Option<String> = query_scalar(
                "SELECT relation_id
                 FROM links
                 WHERE project_id=$1 AND item=$2 AND doc_key=$3 AND active=1",
            )
            .bind(self.p)
            .bind(i)
            .bind(&key)
            .fetch_optional(&mut **self.tx)
            .await?;
            if let Some(existing) = existing {
                return Ok(RelationChange {
                    changed: false,
                    relation_id: existing,
                });
            }
            query(
                "INSERT INTO links(project_id,item,doc_key,relation_id,active) VALUES($1,$2,$3,$4,1)",
            ).bind(self.p).bind(i).bind(&key).bind(&rid).execute(&mut **self.tx).await?;
        } else {
            query("UPDATE links SET active=0 WHERE project_id=$1 AND relation_id=$2")
                .bind(self.p)
                .bind(&rid)
                .execute(&mut **self.tx)
                .await?;
        }
        query("UPDATE projects SET generation=generation+1 WHERE project_id=$1")
            .bind(self.p)
            .execute(&mut **self.tx)
            .await?;
        self.event(
            &t,
            if add { "linked" } else { "unlinked" },
            json!({"type":"knowledge","key":key,"relationId":rid}),
        )
        .await?;
        Ok(RelationChange {
            changed: true,
            relation_id: rid,
        })
    }
}

/// A report describes a particular task definition and the outcomes on which
/// it depended. Neither the event sequence nor task version identifies it.
pub(crate) async fn basis(tx: &mut Tx<'_>, p: &str, t: &Task) -> Result<Value> {
    let mut result = json!({"definition":{"title":t.title,"description":t.description,
        "expectedOutcome":t.expected_outcome,"acceptanceCriteria":t.acceptance_criteria}});
    for (key, sql) in [
        (
            "children",
            "SELECT snapshot FROM tasks WHERE project_id=$1 AND parent=$2 ORDER BY item",
        ),
        (
            "dependencies",
            "SELECT snapshot
             FROM work_dependencies d
             JOIN tasks t ON t.project_id=d.project_id AND t.item=d.target
             WHERE d.project_id=$1 AND d.item=$2
             ORDER BY t.item",
        ),
    ] {
        let rows: Vec<String> = query_scalar(sql)
            .bind(p)
            .bind(t.item)
            .fetch_all(&mut **tx)
            .await?;
        let mut facts = vec![];
        for row in rows {
            let other: Task = serde_json::from_str(&row)?;
            facts.push(json!({"item":other.item,"outcomeVersion":other.outcome_version,"status":other.status}));
        }
        result[key] = Value::Array(facts);
    }
    Ok(result)
}
