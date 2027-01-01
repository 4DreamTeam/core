//! Compact Work results for project context.
use super::*;
use sqlx::Row;

/// Current lifecycle state of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Planned for future execution.
    Planned,
    /// Execution is underway.
    InProgress,
    /// Waiting for resolution or an explicit resume.
    Blocked,
    /// Submitted for review.
    Review,
    /// Completed.
    Done,
    /// Cancelled.
    Cancelled,
}

impl Status {
    pub(crate) fn parse(value: &str) -> Result<Self> {
        use serde::de::value::{Error, StrDeserializer};
        Ok(Self::deserialize(StrDeserializer::<Error>::new(value))?)
    }
}

/// Primary reason for highlighting a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    /// Open questions.
    InputRequired,
    /// A dependency was cancelled.
    DependencyCancelled,
    /// A report awaits review.
    ReviewPending,
    /// The task can be resumed.
    BlockersCleared,
    /// The report basis changed.
    ReportOutdated,
}

/// One entry in a task's ordered list of attention reasons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AttentionReason {
    /// Input is needed.
    InputRequired {
        /// Number of open questions.
        count: i64,
    },
    /// Dependencies were cancelled.
    DependencyCancelled {
        /// Number of cancelled dependencies still blocking this task.
        count: i64,
    },
    /// A report awaits review.
    ReviewPending,
    /// All blockers have been cleared.
    BlockersCleared,
    /// The report basis changed.
    ReportOutdated,
}

/// The project-wide preview omits task bodies, reports and private links.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPreview {
    /// Project-local task number.
    pub item: i64,
    /// Task title.
    pub title: String,
    /// Task version for optimistic updates.
    pub version: i64,
    /// Current task state.
    pub status: Status,
    /// Highest-priority reason, absent when no attention is required.
    pub attention: Option<Attention>,
    /// All applicable reasons. Empty when no attention is required.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attention_reasons: Vec<AttentionReason>,
    /// Assigned user ID, absent for unassigned tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee_user_id: Option<String>,
}

/// Counts of unarchived tasks by status. Absent groups count as zero.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WorkSummary {
    /// Planned tasks.
    pub planned: i64,
    /// Tasks in progress.
    pub in_progress: i64,
    /// Blocked tasks.
    pub blocked: i64,
    /// Tasks awaiting review.
    pub review: i64,
    /// Completed tasks.
    pub done: i64,
    /// Cancelled tasks.
    pub cancelled: i64,
}
pub(crate) async fn resume(tx: &mut Tx<'_>, p: &str) -> Result<(Vec<TaskPreview>, WorkSummary)> {
    let rows = query(
        "SELECT item,title,status,version,attention,snapshot
         FROM tasks WHERE project_id=$1 AND archived=0
         ORDER BY attention,priority DESC,last_activity DESC,item DESC LIMIT 10",
    )
    .bind(p)
    .fetch_all(&mut **tx)
    .await?;
    let counts: Vec<(String, i64)> = query_as(
        "SELECT status,COUNT(*)
         FROM tasks
         WHERE project_id=$1 AND archived=0 GROUP BY status",
    )
    .bind(p)
    .fetch_all(&mut **tx)
    .await?;
    let mut summary = WorkSummary::default();
    for (status, n) in counts {
        match Status::parse(&status)? {
            Status::Planned => summary.planned = n,
            Status::InProgress => summary.in_progress = n,
            Status::Blocked => summary.blocked = n,
            Status::Review => summary.review = n,
            Status::Done => summary.done = n,
            Status::Cancelled => summary.cancelled = n,
        }
    }
    let mut cards = Vec::with_capacity(rows.len());
    for row in rows {
        // Validate the full snapshot and decode typed reasons in the same pass.
        let task: Task<AttentionReason> = serde_json::from_str(row.try_get("snapshot")?)?;
        cards.push(TaskPreview {
            item: row.try_get("item")?,
            title: row.try_get("title")?,
            version: row.try_get("version")?,
            status: Status::parse(row.try_get("status")?)?,
            attention: read::attention(row.try_get("attention")?),
            attention_reasons: task.attention,
            assignee_user_id: task.assignee_user_id,
        });
    }
    Ok((cards, summary))
}
