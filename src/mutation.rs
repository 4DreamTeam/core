//! Command results in every feature profile. The wire format is flat. Only
//! the authenticated command can distinguish variants with identical fields.
use crate::Result;
use crate::{Command, knowledge, project, work};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A successful write or an authorized read of its original receipt.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct MutationResult {
    /// False even for a no-op on first execution. True only on a retry.
    pub replayed: bool,
    /// Values at execution time, independent of later changes.
    #[serde(flatten)]
    pub outcome: MutationOutcome,
}

/// Match on this value in Rust. JSON carries no additional discriminator.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum MutationOutcome {
    /// Project patch.
    UpdateProject(ProjectChange),
    /// Project history restore.
    RestoreProject(ProjectChange),
    /// Knowledge write.
    Knowledge(KnowledgeChange),
    /// Work write.
    Work(WorkChange),
}

/// A single project revision, or the unchanged project.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectChange {
    /// Project version after the command.
    pub version: i64,
    /// Whether a revision was appended.
    pub changed: bool,
    /// Empty when the command left all values intact.
    pub changed_fields: Vec<project::Field>,
}

/// Document identity and local revision.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentChange {
    /// Document key in this project.
    pub key: String,
    /// Starts at one.
    pub version: i64,
}

/// A change to a single directed Knowledge edge.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkChange {
    /// Child key.
    pub key: String,
    /// Parent key.
    pub parent_key: String,
    /// Independent of document revisions.
    pub edge_version: i64,
    /// False after removal.
    pub active: bool,
}

/// Applied cascade totals.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveChange {
    /// Documents archived including the root.
    pub archived_count: usize,
    /// Edges deactivated.
    pub removed_link_count: usize,
    /// New project version only if pins were removed.
    pub project_version: Option<i64>,
}

/// Applied import totals.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportChange {
    /// New documents.
    pub created: usize,
    /// Existing documents with new revisions.
    pub updated: usize,
    /// Existing documents with identical content.
    pub unchanged: usize,
    /// Conflicts explicitly skipped.
    pub skipped: usize,
    /// New edges.
    pub links_created: usize,
    /// Source to destination keys, excluding skipped documents.
    pub keys: BTreeMap<String, String>,
}

/// Each variant corresponds to one Knowledge command.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum KnowledgeChange {
    /// Initial revision.
    Create(DocumentChange),
    /// Edited document.
    Update(DocumentChange),
    /// Historical content saved as a new revision.
    RestoreRevision(DocumentChange),
    /// Reactivation from the archive.
    Restore(DocumentChange),
    /// Added or removed edge.
    Link(LinkChange),
    /// Applied cascade.
    Archive(ArchiveChange),
    /// Applied bundle.
    Import(ImportChange),
}

/// State immediately after one task command.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskChange {
    /// Project-local task number.
    pub item: i64,
    /// Task version. Comments leave it unchanged.
    pub version: i64,
    /// Revision of the basis for a report.
    pub basis_version: i64,
    /// Revision observed by dependents.
    pub outcome_version: i64,
    /// Lifecycle status.
    pub status: work::Status,
    /// Execution cycle identifier.
    pub cycle_id: String,
    /// Absent before a result exists in this cycle.
    #[serde(deserialize_with = "work::saved_result")]
    pub result: Option<work::TaskResult>,
    /// True for an event, including a comment.
    pub changed: bool,
}

/// Task-to-document relation. No task version is returned.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelationChange {
    /// False when adding an existing relation.
    pub changed: bool,
    /// Identity of the added, existing or removed relation.
    pub relation_id: String,
}

/// Work command outcomes, including cases with distinct response fields.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum WorkChange {
    /// Allocated task and effective review setting.
    Create {
        /// Initial task state.
        #[serde(flatten)]
        task: TaskChange,
        /// Includes the project default if omitted on input.
        requires_review: bool,
    },
    /// Planning, ordering or dependency command.
    Plan(TaskChange),
    /// Lifecycle or report command.
    Execute(TaskChange),
    /// Comment or progress.
    Activity(TaskChange),
    /// Opened a blocker.
    BlockerCreated {
        /// Blocked task.
        #[serde(flatten)]
        task: TaskChange,
        /// Use for answers and resolution.
        blocker_id: String,
    },
    /// Answered or resolved a blocker.
    Blocker(TaskChange),
    /// Archive state changed.
    Archive {
        /// Updated task.
        #[serde(flatten)]
        task: TaskChange,
        /// False after restore.
        archived: bool,
    },
    /// Already in the requested archive state.
    ArchiveUnchanged(TaskChange),
    /// Added or removed a reference.
    Relation(RelationChange),
}
impl WorkChange {
    /// State returned by every command except a relation.
    pub fn task(&self) -> Option<&TaskChange> {
        match self {
            Self::Create { task, .. }
            | Self::BlockerCreated { task, .. }
            | Self::Archive { task, .. }
            | Self::Plan(task)
            | Self::Execute(task)
            | Self::Activity(task)
            | Self::Blocker(task)
            | Self::ArchiveUnchanged(task) => Some(task),
            Self::Relation(_) => None,
        }
    }
    pub(crate) fn changed(&self) -> bool {
        match self {
            Self::Relation(r) => r.changed,
            _ => self.task().unwrap().changed,
        }
    }
}

impl MutationResult {
    // Called only after reauthorization and request hash verification.
    pub(crate) fn replay(command: &Command, mut raw: Value) -> Result<Self> {
        use MutationOutcome as O;
        let fields = raw
            .as_object_mut()
            .ok_or_else(|| crate::Error::from_code("invalid_receipt_result"))?;
        ensure!(
            fields.remove("replayed") == Some(Value::Bool(false)),
            "invalid_receipt_result"
        );
        let outcome = match command {
            Command::UpdateProject { version, .. } | Command::RestoreProject { version, .. } => {
                let change = ProjectChange::deserialize(&raw)?;
                let patch = match command {
                    Command::UpdateProject { patch, .. } => Some(patch),
                    _ => None,
                };
                ensure!(
                    project::valid_changes(&change.changed_fields, patch)
                        && change.changed != change.changed_fields.is_empty()
                        && version.checked_add(i64::from(change.changed)) == Some(change.version),
                    "invalid_receipt_result"
                );
                if patch.is_some() {
                    O::UpdateProject(change)
                } else {
                    O::RestoreProject(change)
                }
            }
            Command::Knowledge(cmd) => O::Knowledge(KnowledgeChange::saved(cmd, &raw)?),
            Command::Work(cmd) => O::Work(WorkChange::saved(cmd, raw.clone())?),
        };
        // Require the exact stored shape, including explicit nulls and nested
        // report fields. Object member order is immaterial.
        ensure!(
            serde_json::to_value(&outcome)? == raw,
            "invalid_receipt_result"
        );
        Ok(Self {
            replayed: true,
            outcome,
        })
    }
}
impl KnowledgeChange {
    fn saved(command: &knowledge::Mutation, raw: &Value) -> Result<Self> {
        use knowledge::Mutation as M;
        let document = |key: &str, version: i64| -> Result<DocumentChange> {
            let d = DocumentChange::deserialize(raw)?;
            ensure!(
                d.key == key && version.checked_add(1) == Some(d.version),
                "invalid_receipt_result"
            );
            Ok(d)
        };
        Ok(match command {
            M::Create { record, .. } => Self::Create(document(&record.key, 0)?),
            M::Update { key, version, .. } => Self::Update(document(key, *version)?),
            M::RestoreRevision { key, version, .. } => {
                Self::RestoreRevision(document(key, *version)?)
            }
            M::Restore { key, version } => Self::Restore(document(key, *version)?),
            M::Link {
                key,
                parent,
                add,
                version,
            } => {
                let link = LinkChange::deserialize(raw)?;
                ensure!(
                    &link.key == key
                        && &link.parent_key == parent
                        && link.active == *add
                        // Each add starts from an absent or inactive edge.
                        // Relinking takes expected version zero but keeps the counter.
                        && if *add {
                            *version == 0 && link.edge_version > 0 && link.edge_version % 2 == 1
                        } else {
                            version.checked_add(1) == Some(link.edge_version)
                        },
                    "invalid_receipt_result"
                );
                Self::Link(link)
            }
            M::Archive { confirm, .. } => {
                let a = ArchiveChange::deserialize(raw)?;
                ensure!(
                    a.archived_count > 0
                        && knowledge::confirmed(*confirm, a.archived_count)
                        && a.removed_link_count >= a.archived_count - 1
                        && a.project_version.is_none_or(|v| v > 1),
                    "invalid_receipt_result"
                );
                Self::Archive(a)
            }
            M::Import(request) => {
                let i = ImportChange::deserialize(raw)?;
                ensure!(
                    i.created
                        .checked_add(i.updated)
                        .and_then(|n| n.checked_add(i.unchanged))
                        == Some(i.keys.len())
                        && i.keys.len().checked_add(i.skipped)
                            == Some(request.bundle.records().len())
                        && request.matches_result(&i),
                    "invalid_receipt_result"
                );
                Self::Import(i)
            }
        })
    }
}
impl TaskChange {
    // Only invariants of the returned snapshot belong here. A later command
    // may have invalidated the report, resumed the task or opened a new cycle.
    fn consistent(&self, command: &work::Mutation) -> bool {
        use work::{Mutation as M, Status::*, TaskResult::*};
        let closed = matches!(self.status, Done | Cancelled);
        if !(1..=self.version).contains(&self.outcome_version)
            || !(1..=self.outcome_version).contains(&self.basis_version)
            || (self.outcome_version == self.basis_version
                && (self.result.is_some() || !matches!(self.status, Planned | Blocked)))
        {
            return false;
        }
        // Basis changes advance both counters. A decision also needs at
        // least one prior submission in addition to the decision itself.
        let steps = self.outcome_version - self.basis_version;
        let valid_state = match &self.result {
            Some(Accepted(_) | Rework(_)) if steps < 2 => false,
            Some(Completed(Some(_))) if steps < 2 => false,
            Some(Accepted(p)) => self.status == Done && p.current,
            Some(Completed(_)) => self.status == Done,
            Some(InReview(p)) => matches!(self.status, Review | Blocked) && p.current,
            _ => !matches!(self.status, Done | Review),
        };
        valid_state
            && match command {
                M::Create(_) => {
                    self.status == Planned && self.version == 1 && self.result.is_none()
                }
                M::Execute { action, .. } => steps > 0 && action.matches_result(self),
                M::Blocker { .. } => self.status == Blocked,
                M::Archive { action, .. } => {
                    closed || (!self.changed && matches!(action, work::Archive::Restore))
                }
                M::Activity {
                    action: work::Activity::Progress { .. },
                    ..
                } => !closed,
                M::Plan {
                    action: work::Plan::Update { patch },
                    ..
                } => !closed || patch.allowed_when_closed(),
                M::Plan {
                    action: work::Plan::Dependency { operation, .. },
                    ..
                } => {
                    if closed {
                        matches!(operation, work::Operation::Remove)
                    } else {
                        !self.changed
                            || (self.basis_version > 1
                                && self.status != Review
                                && self
                                    .result
                                    .as_ref()
                                    .and_then(work::TaskResult::report)
                                    .is_none_or(|p| !p.current))
                    }
                }
                _ => true,
            }
    }
}

impl WorkChange {
    fn saved(command: &work::Mutation, mut raw: Value) -> Result<Self> {
        use serde_json::from_value;
        use work::Mutation as M;
        if let M::Relation(action) = command {
            let r: RelationChange = from_value(raw)?;
            if let work::Relation::Remove { relation_id } = action {
                ensure!(
                    r.changed && &r.relation_id == relation_id,
                    "invalid_receipt_result"
                );
            }
            ensure!(
                uuid::Uuid::parse_str(&r.relation_id).is_ok(),
                "invalid_receipt_result"
            );
            return Ok(Self::Relation(r));
        }
        let fields = raw
            .as_object_mut()
            .ok_or_else(|| crate::Error::from_code("invalid_receipt_result"))?;
        let extra = match command {
            M::Create(_) => fields.remove("requiresReview"),
            M::Blocker {
                action: work::Blocker::Create { .. },
                ..
            } => fields.remove("blockerId"),
            M::Archive { .. } if fields.get("changed") == Some(&Value::Bool(true)) => {
                fields.remove("archived")
            }
            _ => None,
        }
        .unwrap_or(Value::Null);
        let t: TaskChange = from_value(raw)?;
        ensure!(
            t.item > 0 && t.consistent(command) && uuid::Uuid::parse_str(&t.cycle_id).is_ok(),
            "invalid_receipt_result"
        );
        if let Some(pointer) = t.result.as_ref().and_then(work::TaskResult::report) {
            ensure!(
                uuid::Uuid::parse_str(&pointer.report_id).is_ok(),
                "invalid_receipt_result"
            );
        }
        if let M::Create(c) = command {
            let requires_review = from_value(extra)?;
            ensure!(
                t.changed && c.requires_review.is_none_or(|v| v == requires_review),
                "invalid_receipt_result"
            );
            return Ok(Self::Create {
                task: t,
                requires_review,
            });
        }
        let (item, version) = command.task_target().expect("existing task command");
        ensure!(
            item == t.item
                && version.is_none_or(|v| v.checked_add(i64::from(t.changed)) == Some(t.version))
                && (t.changed || matches!(command, M::Plan { .. } | M::Archive { .. })),
            "invalid_receipt_result"
        );
        Ok(match command {
            M::Plan { .. } => Self::Plan(t),
            M::Execute { .. } => Self::Execute(t),
            M::Activity { .. } => Self::Activity(t),
            M::Blocker {
                action:
                    work::Blocker::Create {
                        previous_blocker_id,
                        ..
                    },
                ..
            } => {
                let blocker_id: String = from_value(extra)?;
                ensure!(
                    uuid::Uuid::parse_str(&blocker_id).is_ok()
                        && previous_blocker_id.as_ref() != Some(&blocker_id),
                    "invalid_receipt_result"
                );
                Self::BlockerCreated {
                    task: t,
                    blocker_id,
                }
            }
            M::Blocker { .. } => Self::Blocker(t),
            M::Archive { action: a, .. } if t.changed => {
                let archived = from_value(extra)?;
                ensure!(
                    archived == matches!(a, work::Archive::Archive),
                    "invalid_receipt_result"
                );
                Self::Archive { task: t, archived }
            }
            M::Archive { .. } => Self::ArchiveUnchanged(t),
            _ => unreachable!(),
        })
    }
}
