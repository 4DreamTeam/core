//! Replay the lifecycle, blockers and version counters. Events are ordered by task
//! sequence, never by clock time. Keep one task page and one event page in memory.
mod blockers;
use super::*;
use crate::knowledge::binding_at;
use sqlx::{Row, any::AnyRow};

// A host can enable serde_json/preserve_order for the whole dependency graph.
// Work history compares object contents, including nested objects, in key order.
// Array positions (e.g. report materials) remain significant.
fn history_digest(mut value: Value) -> Result<String> {
    value.sort_all_objects();
    crate::checksum::digest(&value)
}

fn stored_digest(raw: String) -> Result<String> {
    history_digest(serde_json::from_str(&raw)?)
}

pub(super) fn report_hash(data: Value, basis: Value, knowledge_seq: i64) -> Result<String> {
    history_digest(Value::Array(vec![data, basis, knowledge_seq.into()]))
}

#[derive(Default)]
struct Counts {
    cycles: i64,
    reports: i64,
    decisions: i64,
    events: i64,
    blockers: i64,
    answers: i64,
}

pub(crate) async fn inspect(
    tx: &mut Tx<'_>,
    p: &str,
    after: i64,
    last: i64,
    tasks: &[AnyRow],
) -> Result<i64> {
    let mut traces = BTreeMap::new();
    for row in tasks {
        let t: Task = serde_json::from_str(&row.try_get::<String, _>("snapshot")?)?;
        traces.insert(row.try_get::<i64, _>("item")?, Trace::new(t));
    }
    let mut counts = Counts::default();
    let mut cursor = (after + 1, 0_i64);
    loop {
        let rows = query(
            "SELECT a.*, t.last_seq,pr.generation,c.actor_id AS opener,c.opened_us,c.reason,c.ended_us,c.outcome,
                r.report_id,r.ordinal,r.cycle_id AS report_cycle,r.at_us AS report_time,
                r.data,r.basis_version,r.basis_snapshot,r.knowledge_seq,d.decision
             FROM activity a JOIN projects pr USING(project_id)
             JOIN tasks t USING(project_id,item) JOIN work_cycles c USING(project_id,item,cycle_id)
             LEFT JOIN work_reports r ON a.report_hash IS NOT NULL AND
               (r.project_id,r.item,r.version)=(a.project_id,a.item,a.task_version)
             LEFT JOIN work_reviews d ON (d.project_id,d.item,d.report_id)=(r.project_id,r.item,r.report_id)
             WHERE a.project_id=$1 AND (a.item,a.seq)>($2,$3) AND a.item<=$4
             ORDER BY a.item,a.seq LIMIT 64")
            .bind(p).bind(cursor.0).bind(cursor.1).bind(last).fetch_all(&mut **tx).await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            cursor = (row.try_get("item")?, row.try_get("seq")?);
            let trace = traces
                .get_mut(&cursor.0)
                .ok_or_else(|| crate::Error::from_code("unknown_task"))?;
            trace.apply(tx, p, &row, &mut counts).await?;
        }
    }
    for row in tasks {
        let item: i64 = row.try_get("item")?;
        let trace = &traces[&item];
        let actual: Task = serde_json::from_str(&row.try_get::<String, _>("snapshot")?)?;
        trace.finish(&actual, row)?;
        counts.blockers += trace.blockers.created();
        counts.answers += trace.blockers.answered();
    }
    // Unmatched rows matter just as much as missing rows. Each event can
    // consume at most one creation or decision, in one cycle of one task.
    macro_rules! count_rows {
        ($table:literal) => {
            concat!(
                "SELECT COUNT(*) FROM ",
                $table,
                " WHERE project_id=$1 AND item>$2 AND item<=$3"
            )
        };
    }
    for (sql, n) in [
        (count_rows!("activity"), counts.events),
        (count_rows!("work_cycles"), counts.cycles),
        (count_rows!("work_reports"), counts.reports),
        (count_rows!("work_reviews"), counts.decisions),
        (count_rows!("work_blockers"), counts.blockers),
        (count_rows!("work_answers"), counts.answers),
    ] {
        let stored: i64 = query_scalar(sql)
            .bind(p)
            .bind(after)
            .bind(last)
            .fetch_one(&mut **tx)
            .await?;
        ensure!(stored == n, "unmatched_history");
    }
    Ok(counts.events)
}

struct Trace {
    task: Task,
    seq: i64,
    last_us: i64,
    ordinal: i64,
    boundary: i64,
    decision: Option<String>,
    pending: Option<(String, i64)>,
    cycles: BTreeSet<String>,
    blockers: blockers::History,
}

impl Trace {
    fn new(mut task: Task) -> Self {
        task.status = "planned".into();
        task.version = 0;
        task.outcome_version = 1;
        task.basis_version = 1;
        task.cycle_id.clear();
        task.result = None;
        task.archived_at = None;
        task.resume_stage = None;
        Self {
            task,
            seq: 0,
            last_us: 0,
            ordinal: 0,
            boundary: 0,
            decision: None,
            pending: None,
            cycles: BTreeSet::new(),
            blockers: blockers::History::default(),
        }
    }

    fn finish(&self, actual: &Task, row: &AnyRow) -> Result<()> {
        let t = &self.task;
        self.blockers.finish()?;
        ensure!(
            self.seq > 0
                && self.pending.is_none()
                && self.seq == row.try_get::<i64, _>("last_seq")?
                && self.last_us == row.try_get::<i64, _>("last_activity")?
                && t.version == actual.version
                && t.updated_at == actual.updated_at,
            "incomplete_task_history"
        );
        ensure!(
            t.result == actual.result
                && t.cycle_id == actual.cycle_id
                && t.status == actual.status
                && t.resume_stage == actual.resume_stage
                && t.requires_review == actual.requires_review
                && t.outcome_version == actual.outcome_version
                && t.basis_version == actual.basis_version
                && t.archived_at == actual.archived_at,
            "invalid_task_outcome"
        );
        Ok(())
    }

    async fn apply(
        &mut self,
        tx: &mut Tx<'_>,
        p: &str,
        row: &AnyRow,
        counts: &mut Counts,
    ) -> Result<()> {
        let e: Value = serde_json::from_str(&row.try_get::<String, _>("event")?)?;
        let kind = e["event"]
            .as_str()
            .ok_or_else(|| crate::Error::from_code("invalid_event"))?;
        let details = &e["details"];
        let actor: String = row.try_get("actor_id")?;
        let cycle: String = row.try_get("cycle_id")?;
        let event_id: String = row.try_get("event_id")?;
        let version: i64 = row.try_get("task_version")?;
        let us: i64 = row.try_get("at_us")?;
        self.seq += 1;
        self.last_us = us;
        counts.events += 1;
        ensure!(
            self.seq == row.try_get::<i64, _>("seq")?
                && e["seq"] == self.seq
                && e["version"] == version
                && e["cycleId"] == cycle
                && e["actorId"] == actor
                && e["id"] == event_id
                && us > 0
                && us % 1000 == 0
                && e["at"] == us / 1000
                && [&event_id, &actor, &cycle]
                    .iter()
                    .all(|id| uuid::Uuid::parse_str(id).is_ok())
                && details.is_object(),
            "invalid_event"
        );

        let t = &mut self.task;
        ensure!(
            (self.seq == 1) == (kind == "created"),
            "missing_task_creation"
        );
        ensure!(
            t.archived_at.is_none() || kind == "restored",
            "invalid_archive_event"
        );
        if self.seq == 1 || (kind == "started" && t.closed()) {
            ensure!(
                self.cycles.insert(cycle.clone())
                    && row.try_get::<String, _>("opener")? == actor
                    && row.try_get::<i64, _>("opened_us")? == us,
                "invalid_cycle_start"
            );
            let reason: Option<String> = row.try_get("reason")?;
            if self.seq == 1 {
                ensure!(
                    reason.is_none() && t.created_at == us / 1000,
                    "invalid_task_creation"
                );
                t.requires_review = details["requiresReview"]
                    .as_bool()
                    .ok_or_else(|| crate::Error::from_code("invalid_review_rule"))?;
            } else {
                ensure!(
                    reason
                        .as_ref()
                        .is_some_and(|s| text(s).is_ok() && details["reason"] == *s),
                    "invalid_reopening"
                );
                t.result = None;
                self.decision = None;
            }
            counts.cycles += 1;
            t.cycle_id = cycle.clone();
        }
        ensure!(t.cycle_id == cycle, "invalid_event_cycle");
        self.blockers.apply(tx, p, t, kind, &e).await?;

        // Dependency synchronization emits zero or more blocker events at
        // the upcoming version before the operation that commits that version.
        let automatic = (kind == "blocker_created" && details["dependsOn"].is_i64())
            || (kind == "blocker_resolved" && details["cause"].is_string());
        let unchanged = matches!(kind, "comment" | "linked" | "unlinked");
        ensure!(
            version == t.version + i64::from(!unchanged),
            "invalid_event_version"
        );
        if let Some((author, time)) = &self.pending {
            ensure!(
                *author == actor
                    && *time == us
                    && (automatic || matches!(kind, "dependency_changed" | "basis_changed")),
                "invalid_dependency_batch"
            );
        }
        if !unchanged && !automatic {
            t.version += 1;
            t.updated_at = us / 1000;
        }
        let witness: Option<String> = row.try_get("report_hash")?;
        if let Some(hash) = witness {
            ensure!(
                matches!(kind, "reported" | "submitted") && !t.closed(),
                "invalid_report_event"
            );
            self.ordinal += 1;
            let report = check_report(tx, p, row, &e, self.ordinal, &hash).await?;
            let seq: i64 = row.try_get("knowledge_seq")?;
            ensure!(
                (self.boundary..=row.try_get::<i64, _>("generation")?).contains(&seq),
                "invalid_report_boundary"
            );
            self.boundary = seq;
            self.decision = row
                .try_get::<Option<String>, _>("decision")?
                .map(stored_digest)
                .transpose()?;
            counts.reports += 1;
            t.result = Some(Outcome {
                state: "reported".into(),
                report_id: Some(report),
                report_current: Some(true),
            });
        } else {
            ensure!(kind != "reported", "missing_report");
        }
        if automatic {
            ensure!(!t.closed(), "invalid_dependency_batch");
            if self.pending.is_none() {
                t.invalidate();
                self.pending = Some((actor, us));
            }
            if kind == "blocker_created" {
                t.block();
            }
        } else {
            let pending = self.pending.take().is_some();
            transition(t, kind, details, pending)?;
        }
        ensure!(
            e["basisVersion"] == t.basis_version && e["outcomeVersion"] == t.outcome_version,
            "invalid_event_counters"
        );
        if matches!(kind, "accepted" | "rework") {
            ensure!(
                details["actorId"] == e["actorId"]
                    && details["at"] == e["at"]
                    && self.decision.take() == Some(history_digest(details.clone())?),
                "invalid_review_decision"
            );
            counts.decisions += 1;
        }
        if matches!(kind, "completed" | "accepted" | "cancelled") {
            ensure!(
                row.try_get::<Option<i64>, _>("ended_us")? == Some(us)
                    && row.try_get::<Option<String>, _>("outcome")?.as_ref() == Some(&t.status),
                "invalid_cycle_outcome"
            );
        }
        if !t.closed() && self.seq == row.try_get::<i64, _>("last_seq")? {
            ensure!(
                row.try_get::<Option<i64>, _>("ended_us")?.is_none(),
                "invalid_current_cycle"
            );
        }
        Ok(())
    }
}

async fn check_report(
    tx: &mut Tx<'_>,
    p: &str,
    row: &AnyRow,
    e: &Value,
    ordinal: i64,
    hash: &str,
) -> Result<String> {
    let id = row
        .try_get::<Option<String>, _>("report_id")?
        .ok_or_else(|| crate::Error::from_code("missing_report_at_version"))?;
    let r: Value = serde_json::from_str(&row.try_get::<String, _>("data")?)?;
    let basis: Value = serde_json::from_str(&row.try_get::<String, _>("basis_snapshot")?)?;
    let boundary: i64 = row.try_get("knowledge_seq")?;
    ensure!(
        uuid::Uuid::parse_str(&id).is_ok()
            && e["details"]["reportId"] == id
            && r["reportId"] == id
            && row.try_get::<i64, _>("ordinal")? == ordinal
            && row.try_get::<String, _>("report_cycle")? == e["cycleId"]
            && row.try_get::<i64, _>("report_time")? == row.try_get::<i64, _>("at_us")?
            && ["actorId", "at", "version", "cycleId", "basisVersion"]
                .iter()
                .all(|key| r[key] == e[key])
            && r["basisVersion"] == row.try_get::<i64, _>("basis_version")?
            && basis["definition"].is_object()
            && basis["children"].is_array()
            && basis["dependencies"].is_array()
            && ["result", "verification"]
                .iter()
                .all(|key| r[key].as_str().is_some_and(|s| text(s).is_ok())),
        "invalid_report_snapshot"
    );
    for m in r["materials"]
        .as_array()
        .ok_or_else(|| crate::Error::from_code("invalid_report_materials"))?
    {
        if m["type"] == "knowledge" {
            let key = m["key"]
                .as_str()
                .ok_or_else(|| crate::Error::from_code("invalid_report_binding"))?;
            let (record, version, text_version, archived) =
                binding_at(tx, p, key, boundary).await?;
            ensure!(
                !archived
                    && m["recordId"] == record
                    && m["version"] == version
                    && m["textVersion"] == text_version,
                "invalid_report_binding"
            );
        }
    }
    ensure!(
        report_hash(r, basis, boundary)? == hash,
        "report_evidence_mismatch"
    );
    Ok(id)
}

fn transition(t: &mut Task, kind: &str, d: &Value, pending: bool) -> Result<()> {
    let closed = t.closed();
    let active = t.is_current(d["reportId"].as_str());
    match kind {
        "comment" => ensure!(
            d["body"].as_str().is_some_and(|s| text(s).is_ok()),
            "invalid_comment"
        ),
        "created" | "linked" | "unlinked" | "moved" | "epic_moved" => (),
        "progress" => ensure!(
            !closed
                && matches!(serde_json::from_value::<Activity>(d.clone()),
                Ok(Activity::Progress {expected_version,summary,next_step,..})
                if expected_version == t.version-1 && text(&summary).is_ok()
                    && next_step.as_ref().is_none_or(|s|text(s).is_ok())),
            "invalid_progress"
        ),
        "updated" | "assignee_changed" | "dependency_changed" | "basis_changed" => {
            if let Some(rule) = d["patch"]["requiresReview"].as_bool() {
                ensure!(!closed, "invalid_review_rule");
                t.requires_review = rule;
            }
            if d.get("newBasisVersion").is_some() {
                ensure!(!closed, "invalid_basis_change");
                if !pending {
                    t.invalidate();
                }
                ensure!(
                    d["newBasisVersion"] == t.basis_version,
                    "invalid_basis_change"
                );
            } else {
                ensure!(
                    !pending && kind != "basis_changed" && (kind != "dependency_changed" || closed),
                    "missing_basis_change"
                );
            }
        }
        "blocker_created" if !closed => {
            if t.status != "blocked" {
                t.outcome_version += 1;
            }
            t.block();
        }
        "blocker_resolved" | "blocker_answered" if t.status == "blocked" => (),
        "archived" if closed => t.archived_at = Some(t.updated_at),
        "restored" if t.archived_at.is_some() => t.archived_at = None,
        _ => {
            t.outcome_version += 1;
            match kind {
                "started" if Action::Start.valid_from(t) => {
                    t.status = if t.resume_stage.take().as_deref() == Some("review") {
                        "review"
                    } else {
                        "in_progress"
                    }
                    .into();
                }
                "reported" if Action::Report.valid_from(t) && active => (),
                "submitted" if Action::Submit.valid_from(t) && active => {
                    ensure!(t.current_report_in("reported"), "invalid_submission");
                    t.change_review(Action::Submit)?;
                }
                "accepted" | "rework" if active => {
                    let (action, expected) = if kind == "accepted" {
                        (Action::Accept, "accept")
                    } else {
                        (Action::Rework, "rework")
                    };
                    ensure!(action.valid_from(t), "invalid_work_transition");
                    ensure!(
                        t.current_report_in("in_review") && d["type"] == expected,
                        "invalid_decision"
                    );
                    t.change_review(action)?;
                }
                "completed"
                    if Action::Complete.valid_from(t)
                        && !Action::Complete.requires_acceptance(t) =>
                {
                    t.complete()
                }
                "review_withdrawn" if Action::WithdrawReview.valid_from(t) => {
                    t.change_review(Action::WithdrawReview)?
                }
                "returned_to_plan" if Action::ReturnToPlan.valid_from(t) => {
                    t.status = "planned".into()
                }
                "cancelled" if Action::Cancel.valid_from(t) => t.cancel(),
                _ => bail!("invalid_work_transition"),
            }
        }
    }
    Ok(())
}
