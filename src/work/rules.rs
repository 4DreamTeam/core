//! Decisions about a task, independent of transport, storage and command payloads.
use super::{Access, Execute, Level, Outcome, Task};
use crate::Result;
use serde_json::Value;

pub(super) fn closed(status: &str) -> bool {
    matches!(status, "done" | "cancelled")
}

pub(super) fn ancestor_closed(status: &str, archived: bool, allow_closed: bool) -> bool {
    archived || (!allow_closed && closed(status))
}

// Decisions require every saved Knowledge target. Only execution records
// those requirements for replay. A card can disclose only the denial.
pub(super) fn materials_available(
    raw: &str,
    access: &Access,
    mut record: impl FnMut(&str),
) -> Result<bool> {
    let saved: Value = serde_json::from_str(raw)?;
    for material in saved["materials"]
        .as_array()
        .ok_or_else(|| crate::Error::from_code("invalid_report"))?
    {
        if material["type"] == "knowledge" {
            let key = material["key"]
                .as_str()
                .ok_or_else(|| crate::Error::from_code("invalid_report"))?;
            if !access.can(key, Level::Read) {
                return Ok(false);
            }
            record(key);
        }
    }
    Ok(true)
}

/// Execution commands considered by the card, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Begin, resume or reopen.
    Start,
    /// Save a report.
    Report,
    /// Send a report for review.
    Submit,
    /// Finish without formal acceptance.
    Complete,
    /// Approve the submitted report.
    Accept,
    /// Request changes.
    Rework,
    /// Recall a submission.
    WithdrawReview,
    /// Stop execution and resume planning.
    ReturnToPlan,
    /// Cancel the task.
    Cancel,
}

impl From<&Execute> for Action {
    fn from(command: &Execute) -> Self {
        match command {
            Execute::Start { .. } => Self::Start,
            Execute::Report { .. } => Self::Report,
            Execute::Submit { .. } => Self::Submit,
            Execute::Complete { .. } => Self::Complete,
            Execute::Accept { .. } => Self::Accept,
            Execute::Rework { .. } => Self::Rework,
            Execute::WithdrawReview { .. } => Self::WithdrawReview,
            Execute::ReturnToPlan { .. } => Self::ReturnToPlan,
            Execute::Cancel { .. } => Self::Cancel,
        }
    }
}

use Action::*;

impl Action {
    fn review_transition(self) -> (&'static str, &'static str) {
        match self {
            Submit => ("in_review", "review"),
            Accept => ("accepted", "done"),
            Rework => ("rework", "in_progress"),
            WithdrawReview => ("reported", "in_progress"),
            _ => unreachable!("expected a review transition"),
        }
    }

    pub(super) const ALL: [Self; 9] = [
        Start,
        Report,
        Submit,
        Complete,
        Accept,
        Rework,
        WithdrawReview,
        ReturnToPlan,
        Cancel,
    ];

    pub(super) fn checks_dependencies(self) -> bool {
        matches!(self, Start | Submit | Complete | Accept)
    }

    pub(super) fn checks_children(self) -> bool {
        matches!(self, Submit | Complete | Accept | Cancel)
    }

    pub(super) fn requires_acceptance<R>(self, task: &Task<R>) -> bool {
        self == Complete && task.requires_review
    }

    pub(super) fn valid_from<R>(self, task: &Task<R>) -> bool {
        match self {
            Start => matches!(task.status.as_str(), "planned" | "blocked") || task.closed(),
            Report | Submit | Complete => matches!(task.status.as_str(), "planned" | "in_progress"),
            Accept | Rework | WithdrawReview => task.status == "review",
            ReturnToPlan => task.status == "in_progress",
            Cancel => !task.closed(),
        }
    }
}

impl Execute {
    pub(super) fn named_report(&self) -> Option<&String> {
        match self {
            Self::Submit {
                report: super::Submission::Existing { report_id },
            }
            | Self::Accept { report_id, .. }
            | Self::Rework { report_id, .. } => Some(report_id),
            _ => None,
        }
    }

    pub(crate) fn matches_result(&self, t: &crate::TaskChange) -> bool {
        use super::{Status, TaskResult};
        let action = Action::from(self);
        match action {
            Start => matches!(t.status, Status::InProgress | Status::Review),
            ReturnToPlan => t.status == Status::Planned,
            Cancel => t.status == Status::Cancelled,
            Complete => matches!(t.result, Some(TaskResult::Completed(_))),
            Report => {
                matches!(&t.result, Some(TaskResult::Reported(p)) if p.current)
                    && matches!(t.status, Status::Planned | Status::InProgress)
            }
            Submit | Accept | Rework | WithdrawReview => {
                let (state, status) = action.review_transition();
                t.result.as_ref().is_some_and(|r| {
                    r.state() == state
                        && r.report().is_some_and(|p| {
                            p.current && self.named_report().is_none_or(|id| *id == p.report_id)
                        })
                }) && Status::parse(status).is_ok_and(|s| s == t.status)
            }
        }
    }
}

#[derive(Default)]
pub(super) struct GraphFacts {
    pub blockers: i64,
    pub dependencies: i64,
    pub unfinished_children: i64,
    pub unmet: i64,
    // Cards prefetch these guards. Commands recheck them after validating
    // the reopen reason or matching the supplied report ID.
    pub ancestor_closed: bool,
    pub report_unavailable: bool,
}

impl<R> Task<R> {
    pub(crate) fn archived(&self) -> bool {
        self.archived_at.is_some()
    }
    pub(super) fn current_report(&self) -> Option<&Outcome> {
        self.result
            .as_ref()
            .filter(|r| r.report_current == Some(true))
    }
    pub(super) fn current_report_in(&self, state: &str) -> bool {
        self.current_report().is_some_and(|r| r.state == state)
    }
    pub(super) fn is_current(&self, id: Option<&str>) -> bool {
        self.current_report()
            .is_some_and(|r| r.report_id.as_deref() == id)
    }

    // The writer and the history verifier share state changes. Only the
    // verifier can validate event witnesses and historical cycle boundaries.
    pub(super) fn complete(&mut self) {
        let outcome = self.result.get_or_insert(Outcome {
            state: String::new(),
            report_id: None,
            report_current: None,
        });
        outcome.state = "completed".into();
        self.status = "done".into();
    }

    pub(super) fn cancel(&mut self) {
        if let Some(r) = &mut self.result
            && r.state == "in_review"
        {
            r.state = "reported".into();
        }
        self.status = "cancelled".into();
        self.resume_stage = None;
    }

    pub(super) fn change_review(&mut self, action: Action) -> crate::Result<()> {
        let (state, status) = action.review_transition();
        let report = self
            .result
            .as_mut()
            .ok_or_else(|| crate::Error::from_code("missing_report"))?;
        report.state = state.into();
        self.status = status.into();
        Ok(())
    }
}

// Cards show all reasons in presentation order. Execution checks the graph
// before review policy, and checks material access before report freshness.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
/// A failed guard, in the order used for card advice.
pub enum Denial {
    /// Write access is missing.
    Permission,
    /// Task is archived.
    Archived,
    /// Unavailable in this state.
    Transition,
    /// Formal acceptance required.
    Review,
    /// Unresolved blockers.
    Blockers,
    /// Unfinished prerequisites.
    Dependencies,
    /// Unfinished children.
    Children,
    /// A closed or archived ancestor prevents reopening.
    AncestorClosed,
    /// A material of the current submission cannot be read.
    ResourceUnavailable,
    /// No current submission.
    Report,
}
impl serde::Serialize for Denial {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}
impl Denial {
    // Presentation order puts review policy before the graph. The command
    // must surface the first failing graph guard first.
    pub(super) fn command_priority(&self) -> u8 {
        match self {
            Self::Permission => 0,
            Self::Archived => 1,
            Self::Transition => 2,
            Self::Blockers => 3,
            Self::Dependencies => 4,
            Self::Children => 5,
            Self::Review => 6,
            Self::AncestorClosed | Self::ResourceUnavailable => 7,
            Self::Report => 8,
        }
    }

    /// Stable wire error code.
    pub fn code(self) -> &'static str {
        match self {
            Self::Permission => "permission_denied",
            Self::Archived => "task_archived",
            Self::Transition => "invalid_transition",
            Self::Review => "review_required",
            Self::Blockers => "open_blockers",
            Self::Dependencies => "unmet_dependencies",
            Self::Children => "unfinished_children",
            Self::AncestorClosed => "ancestor_closed",
            Self::ResourceUnavailable => "resource_unavailable",
            Self::Report => "invalid_report",
        }
    }
}

impl GraphFacts {
    pub(super) fn has_blockers(&self) -> bool {
        self.blockers > 0
    }
    pub(super) fn has_unmet(&self) -> bool {
        self.unmet > 0
    }

    pub(super) fn reasons<R>(&self, t: &Task<R>, action: Action, write: bool) -> Vec<Denial> {
        let mut reasons = Vec::new();
        if !write {
            reasons.push(Denial::Permission);
        }
        if t.archived() {
            reasons.push(Denial::Archived);
        }
        if !action.valid_from(t) {
            reasons.push(Denial::Transition);
        }
        if action.requires_acceptance(t) {
            reasons.push(Denial::Review);
        }
        if action.checks_dependencies() {
            if self.has_blockers() {
                reasons.push(Denial::Blockers);
            }
            if self.has_unmet() {
                reasons.push(Denial::Dependencies);
            }
        }
        if action.checks_children() && self.unfinished_children > 0 {
            reasons.push(Denial::Children);
        }
        if action == Start && self.ancestor_closed {
            reasons.push(Denial::AncestorClosed);
        }
        if matches!(action, Accept | Rework) {
            if !t.current_report_in("in_review") {
                reasons.push(Denial::Report);
            } else if self.report_unavailable {
                reasons.push(Denial::ResourceUnavailable);
            }
        }
        reasons
    }

    pub(super) fn next_step<R>(&self, t: &Task<R>, write: bool) -> Option<String> {
        if !write || t.archived() || t.closed() {
            return None;
        }
        if t.status == "blocked" {
            let mut steps = vec![];
            if self.dependencies > 0 {
                steps.push("Wait for dependencies to be done. Their blockers clear automatically.");
            }
            if self.blockers > self.dependencies {
                steps.push("After each manual condition is met, use work_blocker to resolve it by blockerId.");
            }
            steps.push("With zero open blockers explicitly call work_execute start to resume.");
            return Some(steps.join(" "));
        }
        let submit = self.reasons(t, Submit, write);
        if submit.contains(&Denial::Dependencies) || submit.contains(&Denial::Blockers) {
            return Some(
                "Resolve blockers and finish dependencies before starting or closing.".into(),
            );
        }
        if submit.contains(&Denial::Children) {
            return Some(
                "Finish or cancel remaining children before submission or closure.".into(),
            );
        }
        let complete = self.reasons(t, Complete, write).is_empty();
        let step = if self.report_unavailable {
            "Restore access to the current report materials before review."
        } else if WithdrawReview.valid_from(t) {
            "Check current_report before accept or rework by reportId."
        } else if Start.valid_from(t) {
            if complete {
                "Use work_execute complete when verified, submit for review, or start to begin."
            } else {
                "Use work_execute start to begin or submit for required review."
            }
        } else if t
            .result
            .as_ref()
            .is_some_and(|r| r.report_current == Some(false) || r.state == "rework")
        {
            "Prepare a new report against the current criteria."
        } else if complete {
            "Complete when verified or submit for review."
        } else {
            "Submit for review when ready."
        };
        Some(step.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_order_and_command_priority_are_distinct() {
        let task: Task = Task {
            status: "planned".into(),
            requires_review: true,
            ..Default::default()
        };
        let graph = GraphFacts {
            unfinished_children: 1,
            ..Default::default()
        };
        let reasons = graph.reasons(&task, Complete, true);
        assert_eq!(reasons, [Denial::Review, Denial::Children]);
        assert_eq!(
            reasons.into_iter().min_by_key(Denial::command_priority),
            Some(Denial::Children)
        );
        assert!(graph.reasons(&task, Report, true).is_empty());
        assert!(graph.next_step(&task, false).is_none());
    }
}
