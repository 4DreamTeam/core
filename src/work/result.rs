//! Authorized Work results and their compact transport representation.
use super::*;
use crate::Page;
use serde::ser::SerializeMap;
mod history;
pub use history::*;

/// One position in the requested batch.
#[derive(Debug)]
pub struct WorkRow {
    /// Requested project-local number, including on failure.
    pub item: i64,
    /// Only this selector failed on Err. Storage and batch errors abort the call.
    pub result: std::result::Result<WorkView, RowError>,
}

/// Recoverable selector failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowError {
    /// No visible task, report, blocker or event at this address.
    ResourceUnavailable,
    /// Request 1–10 events or omit the count.
    InvalidActivityLimit,
    /// Restart pagination with current grants and filters.
    InvalidCursor,
    /// Page size outside 1–100.
    InvalidLimit,
}

impl RowError {
    /// Additional guidance for a selector, when available.
    pub fn hint(self) -> Option<&'static str> {
        match self {
            Self::InvalidActivityLimit => {
                Some("Omit recentActivity for a plain card or request 1–10 events.")
            }
            _ => None,
        }
    }
}

/// One authorized view. Reports by ID and by current pointer share a shape.
#[derive(Debug)]
pub enum WorkView {
    /// Compact task and optional history.
    Card(Box<CardView>),
    /// Full task definition and ordering.
    Plan(Box<TaskPlan>),
    /// One blocker with resolution if closed.
    Blocker(Stored<BlockerRecord>),
    /// Full evidence and review.
    Report(Stored<SavedReport>),
    /// Newest answer first.
    BlockerAnswers(Page<Stored<Answer>>),
    /// Newest task event first.
    Activity(Page<Stored<Event>>),
    /// Latest report first, without evidence bodies.
    Reports(Page<ReportSummary>),
    /// Most recently opened first.
    Blockers(Page<Stored<BlockerRecord>>),
    /// Prerequisites in number order.
    Dependencies(Page<TaskSummary>),
    /// Tasks requiring this task in number order.
    Dependents(Page<TaskSummary>),
    /// Visible active Knowledge links by key.
    References(Page<Reference>),
    /// Children in sibling order, archived last.
    Children(Page<TaskSummary>),
    /// One addressed event for an embedded host.
    Event(Stored<Event>),
}

/// Card plus explicitly requested additions.
#[derive(Debug)]
pub struct CardView {
    /// Compact task fields.
    pub card: Card,
    /// Visible total only for extended host reads.
    pub knowledge_count: Option<usize>,
    /// Newest first, absent on a plain card.
    pub activity: Option<Vec<Stored<Event>>>,
}

/// Active outgoing Knowledge reference.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    /// Current visible document key.
    pub key: String,
    /// Identity of this particular link.
    pub relation_id: String,
    pub(super) kind: &'static str,
    pub(super) direction: &'static str,
}

/// State and permission checks before command-specific argument validation.
#[derive(Debug, Serialize)]
pub struct Availability {
    /// True if no guard failed at read time.
    pub allowed: bool,
    /// All failed guards in presentation order.
    pub reasons: Vec<Denial>,
}

/// Identity and freshness of the report attached to a task.
#[derive(Debug, PartialEq, Eq)]
pub struct ReportPointer {
    /// Stable report identifier.
    pub report_id: String,
    /// False if changes invalidated the report basis.
    pub current: bool,
}

/// Latest result in this cycle, independent of the task status.
#[derive(Debug, PartialEq, Eq)]
pub enum TaskResult {
    /// Saved or withdrawn.
    Reported(ReportPointer),
    /// Awaiting review.
    InReview(ReportPointer),
    /// Changes requested.
    Rework(ReportPointer),
    /// Approved.
    Accepted(ReportPointer),
    /// Direct completion may have no report.
    Completed(Option<ReportPointer>),
}

impl TaskResult {
    pub(super) fn state(&self) -> &'static str {
        match self {
            Self::Reported(_) => "reported",
            Self::InReview(_) => "in_review",
            Self::Rework(_) => "rework",
            Self::Accepted(_) => "accepted",
            Self::Completed(_) => "completed",
        }
    }

    /// Report selected by CurrentReport, even when outdated.
    pub fn report(&self) -> Option<&ReportPointer> {
        match self {
            Self::Completed(p) => p.as_ref(),
            Self::Reported(p) | Self::InReview(p) | Self::Rework(p) | Self::Accepted(p) => Some(p),
        }
    }
}

impl Serialize for TaskResult {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let state = self.state();
        let mut m = s.serialize_map(Some(3))?;
        m.serialize_entry("state", state)?;
        m.serialize_entry("reportId", &self.report().map(|r| &r.report_id))?;
        m.serialize_entry("reportCurrent", &self.report().map(|r| r.current))?;
        m.end()
    }
}

pub(crate) fn saved_result<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<TaskResult>, D::Error> {
    let raw = Option::<Outcome>::deserialize(d)?;
    convert_result(&raw).map_err(serde::de::Error::custom)
}
pub(super) fn task_result<R>(t: &Task<R>) -> Result<Option<TaskResult>> {
    convert_result(&t.result)
}
fn convert_result(raw: &Option<Outcome>) -> Result<Option<TaskResult>> {
    raw.as_ref()
        .map(|r| {
            let pointer = match (&r.report_id, r.report_current) {
                (Some(id), Some(current)) => ReportPointer {
                    report_id: id.clone(),
                    current,
                },
                (None, None) if r.state == "completed" => return Ok(TaskResult::Completed(None)),
                _ => bail!("invalid_task_result"),
            };
            Ok(match r.state.as_str() {
                "reported" => TaskResult::Reported(pointer),
                "in_review" => TaskResult::InReview(pointer),
                "rework" => TaskResult::Rework(pointer),
                "accepted" => TaskResult::Accepted(pointer),
                "completed" => TaskResult::Completed(Some(pointer)),
                _ => bail!("invalid_task_result"),
            })
        })
        .transpose()
}
fn zero(n: &usize) -> bool {
    *n == 0
}
/// Full planning values, including empty collections and unset fields.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    /// Project-local task number.
    pub item: i64,
    /// Ordered reasons, empty when none apply.
    pub attention: Vec<AttentionReason>,
    /// Task title.
    pub title: String,
    /// Parent number, absent at root level.
    pub parent: Option<i64>,
    /// Full description if supplied.
    pub description: Option<String>,
    /// Expected result if supplied.
    pub expected_outcome: Option<String>,
    /// Complete criteria in plan order.
    pub acceptance_criteria: Vec<String>,
    /// Labels in stored order.
    pub labels: Vec<String>,
    /// Priority if assigned.
    pub priority: Option<Priority>,
    /// Scheduled YYYY-MM-DD date if set.
    pub planned_start_date: Option<String>,
    /// Planned hours if set.
    pub planned_duration_hours: Option<i64>,
    /// Whether completion requires acceptance.
    pub requires_review: bool,
    /// Whether this task belongs to the epic order.
    pub is_epic: bool,
    /// Task version for optimistic writes.
    pub version: i64,
    /// Revision of the inputs governing report validity.
    pub basis_version: i64,
    /// Revision visible to dependents.
    pub outcome_version: i64,
    /// Lifecycle state.
    pub status: Status,
    /// Stage to resume after blockers, absent when unblocked.
    pub resume_stage: Option<Status>,
    /// Current execution cycle.
    pub cycle_id: String,
    /// Latest result if any.
    pub result: Option<TaskResult>,
    /// Assigned user if any.
    pub assignee_user_id: Option<String>,
    /// Archive time in Unix milliseconds if archived.
    pub archived_at: Option<i64>,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
    /// Last task update in Unix milliseconds.
    pub updated_at: i64,
    /// Revision of sibling order.
    pub order_version: i64,
    /// Revision of epic order.
    pub epic_order_version: i64,
}
/// Compact task. Expected outcome is limited to 500 Unicode scalar values.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    /// Project-local task number.
    pub item: i64,
    /// Task title.
    pub title: String,
    /// Task version for optimistic writes.
    pub version: i64,
    /// Lifecycle state.
    pub status: Status,
    /// Revision of the inputs governing report validity.
    pub basis_version: i64,
    /// Revision visible to dependents.
    pub outcome_version: i64,
    /// Current execution cycle.
    pub cycle_id: String,
    /// Latest result if any.
    pub result: Option<TaskResult>,
    /// Whether completion requires acceptance.
    pub requires_review: bool,
    /// Revision of sibling order.
    pub order_version: i64,
    /// Number of unresolved blockers.
    pub open_blockers: i64,
    /// First ten visible active keys.
    pub knowledge: Vec<String>,
    /// Whether this task belongs to the epic order.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_epic: bool,
    /// Epic order revision, absent for ordinary tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epic_order_version: Option<i64>,
    /// Labels in stored order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Ordered reasons, empty when none apply.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attention: Vec<AttentionReason>,
    /// Highest ranked reason if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_attention: Option<Attention>,
    /// Total criteria, zero if absent.
    #[serde(skip_serializing_if = "zero")]
    pub criteria_count: usize,
    /// Expected result if supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_outcome: Option<String>,
    /// True if expected outcome exceeds 500 Unicode scalar values.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outcome_truncated: bool,
    /// Parent number, absent at root level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<i64>,
    /// Priority if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Scheduled YYYY-MM-DD date if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planned_start_date: Option<String>,
    /// Planned hours if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planned_duration_hours: Option<i64>,
    /// Assigned user if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee_user_id: Option<String>,
    /// Stage to resume after blockers, absent when unblocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_stage: Option<Status>,
    /// Archive time in Unix milliseconds if archived.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    /// Suggested next step when actionable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_step: Option<String>,
    /// Guard decisions for local_tasks and embedded hosts only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<BTreeMap<Action, Availability>>,
    /// More visible links available via References.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub knowledge_truncated: bool,
}
impl TaskPlan {
    pub(super) fn new(
        t: &Task<AttentionReason>,
        order_version: i64,
        epic_order_version: i64,
    ) -> Result<Self> {
        Ok(Self {
            item: t.item,
            attention: t.attention.clone(),
            title: t.title.clone(),
            parent: t.parent,
            description: t.description.clone(),
            expected_outcome: t.expected_outcome.clone(),
            acceptance_criteria: t.acceptance_criteria.clone(),
            labels: t.labels.clone(),
            priority: t.priority,
            planned_start_date: t.planned_start_date.clone(),
            planned_duration_hours: t.planned_duration_hours,
            requires_review: t.requires_review,
            is_epic: t.is_epic,
            version: t.version,
            basis_version: t.basis_version,
            outcome_version: t.outcome_version,
            status: Status::parse(&t.status)?,
            resume_stage: t.resume_stage.as_deref().map(Status::parse).transpose()?,
            cycle_id: t.cycle_id.clone(),
            result: task_result(t)?,
            assignee_user_id: t.assignee_user_id.clone(),
            archived_at: t.archived_at,
            created_at: t.created_at,
            updated_at: t.updated_at,
            order_version,
            epic_order_version,
        })
    }
}

impl Serialize for WorkRow {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut row = s.serialize_map(None)?;
        row.serialize_entry("item", &self.item)?;
        fn page<M: SerializeMap, T: Serialize>(
            row: &mut M,
            name: &str,
            p: &Page<T>,
        ) -> std::result::Result<(), M::Error> {
            row.serialize_entry("nextCursor", &p.next_cursor)?;
            row.serialize_entry(name, &p.items)
        }
        use WorkView::*;
        match &self.result {
            Err(e) => {
                row.serialize_entry("error", e)?;
                if let Some(hint) = e.hint() {
                    row.serialize_entry("hint", hint)?;
                }
            }
            Ok(view) => match view {
                Card(c) => {
                    row.serialize_entry("card", &c.card)?;
                    if let Some(n) = c.knowledge_count {
                        row.serialize_entry("knowledgeCount", &n)?;
                    }
                    if let Some(a) = &c.activity {
                        row.serialize_entry("activity", a)?;
                    }
                }
                Plan(p) => row.serialize_entry("plan", p)?,
                Blocker(b) => row.serialize_entry("blocker", b)?,
                Report(r) => row.serialize_entry("report", r)?,
                Event(e) => row.serialize_entry("event", e)?,
                BlockerAnswers(p) => page(&mut row, "blocker_answers", p)?,
                Activity(p) => page(&mut row, "activity", p)?,
                Reports(p) => page(&mut row, "reports", p)?,
                Blockers(p) => page(&mut row, "blockers", p)?,
                Dependencies(p) => page(&mut row, "dependencies", p)?,
                Dependents(p) => page(&mut row, "dependents", p)?,
                References(p) => page(&mut row, "references", p)?,
                Children(p) => page(&mut row, "children", p)?,
            },
        }
        row.end()
    }
}
