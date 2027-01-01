use super::*;
use serde::Deserializer;

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}
fn required<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord,
)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Task priority from least to most urgent.")]
pub enum Priority {
    #[cfg_attr(doc, doc = "Lowest priority.")]
    Low = 1,
    #[cfg_attr(doc, doc = "Between low and high.")]
    Medium,
    #[cfg_attr(doc, doc = "Above medium.")]
    High,
    #[cfg_attr(doc, doc = "Highest priority.")]
    Critical,
}

#[derive(Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Initial task plan. Supply a nonblank title even when using Default."
)]
pub struct Create {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Optional actor ID checked by Policy.")]
    pub assignee_user_id: Option<String>,
    #[cfg_attr(doc, doc = "Single line up to 200 characters.")]
    pub title: String,
    #[cfg_attr(doc, doc = "Parent task number, absent at project root.")]
    pub parent: Option<i64>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Optional details, up to 65536 UTF-8 bytes.")]
    pub description: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Optional statement of success.")]
    pub expected_outcome: Option<String>,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Ordered criteria, at most 100. An empty list clears them.")]
    pub acceptance_criteria: Vec<String>,
    #[serde(default)]
    #[cfg_attr(doc, doc = "At most 50 distinct labels after normalization.")]
    pub labels: Vec<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Priority")]
    #[cfg_attr(doc, doc = "Optional priority for sorting and filtering.")]
    pub priority: Option<Priority>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Optional calendar date in YYYY-MM-DD form.")]
    pub planned_start_date: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "i64")]
    #[cfg_attr(doc, doc = "Optional positive number of hours.")]
    pub planned_duration_hours: Option<i64>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    #[cfg_attr(doc, doc = "None inherits the project default at creation.")]
    pub requires_review: Option<bool>,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Include this task in epic ordering.")]
    pub is_epic: bool,
}
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Partial plan edit. None keeps any field. For nested options Some(None) clears and Some(Some(value)) sets. An identical plan keeps the version and report validity."
)]
pub struct Patch {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Assign an eligible actor or clear the assignment.")]
    pub assignee_user_id: Option<Option<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(
        doc,
        doc = "Replace the title. Changing it invalidates current evidence."
    )]
    pub title: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    #[cfg_attr(doc, doc = "Ordered criteria, at most 100. An empty list clears them.")]
    pub acceptance_criteria: Option<Vec<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    #[cfg_attr(doc, doc = "At most 50 distinct labels after normalization.")]
    pub labels: Option<Vec<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    #[cfg_attr(doc, doc = "Change the review requirement for this task.")]
    pub requires_review: Option<bool>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    #[cfg_attr(doc, doc = "Add or remove epic status.")]
    pub is_epic: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Replace or clear the description.")]
    pub description: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Replace or clear the expected result.")]
    pub expected_outcome: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Set a YYYY-MM-DD date or remove it.")]
    pub planned_start_date: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Set positive whole hours or clear the estimate.")]
    pub planned_duration_hours: Option<Option<i64>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Set priority or return to unprioritized.")]
    pub priority: Option<Option<Priority>>,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Optimistic guard for one sibling list.")]
pub struct Order {
    #[serde(deserialize_with = "required")]
    #[schemars(required, extend("type" = ["integer", "null"]))]
    #[cfg_attr(doc, doc = "Parent number, None for the root list.")]
    pub parent: Option<i64>,
    #[cfg_attr(
        doc,
        doc = "Current order_version of this group, independent of task version."
    )]
    pub version: i64,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Dependency change.")]
pub enum Operation {
    #[cfg_attr(doc, doc = "Require another task.")]
    Add,
    #[cfg_attr(doc, doc = "Drop a prerequisite.")]
    Remove,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Choose the target archive state.")]
pub enum Archive {
    #[cfg_attr(doc, doc = "Archive a closed task.")]
    Archive,
    #[cfg_attr(doc, doc = "Return a task to active listings.")]
    Restore,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[cfg_attr(doc, doc = "Evidence saved against the current task basis.")]
pub struct Report {
    #[cfg_attr(doc, doc = "Description of the outcome.")]
    pub result: String,
    #[cfg_attr(doc, doc = "Checks performed and their results.")]
    pub verification: String,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Supporting references in display order, empty if omitted.")]
    pub materials: Vec<Material>,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Destination within a sibling or epic ordering.")]
pub enum Placement {
    #[cfg_attr(doc, doc = "Start of the list.")]
    First,
    #[cfg_attr(doc, doc = "End of the list.")]
    Last,
    #[cfg_attr(doc, doc = "Insert before a peer.")]
    Before {
        #[cfg_attr(doc, doc = "Peer task number.")]
        item: i64,
    },
    #[cfg_attr(doc, doc = "Insert after a peer.")]
    After {
        #[cfg_attr(doc, doc = "Peer task number.")]
        item: i64,
    },
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Change the plan using the current task version.")]
pub enum Plan {
    #[cfg_attr(
        doc,
        doc = "Apply a partial edit. No effective change returns changed=false."
    )]
    Update {
        #[cfg_attr(doc, doc = "Fields to edit.")]
        patch: Patch,
    },
    #[cfg_attr(doc, doc = "Reparent or reorder a task.")]
    Move {
        #[serde(deserialize_with = "required")]
        #[schemars(required, extend("type" = ["integer", "null"]))]
        #[cfg_attr(doc, doc = "Destination parent, None moves to root.")]
        parent: Option<i64>,
        #[cfg_attr(doc, doc = "Position within the destination group.")]
        placement: Placement,
        #[cfg_attr(doc, doc = "One guard per distinct source or destination group.")]
        expected_orders: Vec<Order>,
    },
    #[cfg_attr(doc, doc = "Reorder an epic in a calendar bucket.")]
    EpicMove {
        #[serde(deserialize_with = "required")]
        #[schemars(required, extend("type" = ["string", "null"]))]
        #[cfg_attr(doc, doc = "Destination date, None for unscheduled epics.")]
        planned_start_date: Option<String>,
        #[cfg_attr(doc, doc = "Position within the destination group.")]
        placement: Placement,
        #[cfg_attr(doc, doc = "Project-wide epic order counter from the latest read.")]
        expected_epic_order_version: i64,
    },
    #[cfg_attr(doc, doc = "Edit one prerequisite.")]
    Dependency {
        #[cfg_attr(doc, doc = "Add or remove the dependency.")]
        operation: Operation,
        #[cfg_attr(doc, doc = "Prerequisite task number.")]
        depends_on: i64,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(
    doc,
    doc = "Supporting reference. Reports bind Knowledge versions when saved, activity links remain live."
)]
pub enum Material {
    /// Supply the key and optional label. Saving a report binds the current
    /// recordId, version and textVersion. Use textVersion for get_revision.
    Knowledge {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional display text.")]
        label: Option<String>,
    },
    #[cfg_attr(doc, doc = "Reference another task.")]
    Work {
        #[cfg_attr(doc, doc = "Project-local task number starting at one.")]
        item: i64,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional display text.")]
        label: Option<String>,
    },
    #[cfg_attr(doc, doc = "Link to an external resource.")]
    Url {
        #[cfg_attr(doc, doc = "Absolute web address.")]
        url: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional display text.")]
        label: Option<String>,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Evidence for review.")]
pub enum Submission {
    #[cfg_attr(doc, doc = "Save and submit fresh evidence atomically.")]
    New {
        #[cfg_attr(doc, doc = "Description of the outcome.")]
        result: String,
        #[cfg_attr(doc, doc = "Checks performed and their results.")]
        verification: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Supporting references in display order, empty if omitted.")]
        materials: Vec<Material>,
    },
    /// Submit a current saved report without refreshing its materials.
    Existing {
        #[cfg_attr(doc, doc = "Identifier of a saved current report.")]
        report_id: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(
    doc,
    doc = "Lifecycle action. Core rechecks permission, status, dependencies and report freshness."
)]
pub enum Execute {
    #[cfg_attr(
        doc,
        doc = "Start or resume explicitly. Reopening a closed task starts a new cycle."
    )]
    Start {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Required for reopening, otherwise optional.")]
        reason: Option<String>,
    },
    #[cfg_attr(doc, doc = "Save evidence without submitting.")]
    Report {
        #[cfg_attr(doc, doc = "New result and verification.")]
        report: Report,
    },
    #[cfg_attr(doc, doc = "Request review.")]
    Submit {
        #[cfg_attr(doc, doc = "New evidence or a current saved report.")]
        report: Submission,
    },
    #[cfg_attr(doc, doc = "Accept the submitted result.")]
    Accept {
        #[cfg_attr(doc, doc = "ID of the report under review.")]
        report_id: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional decision note.")]
        comment: Option<String>,
    },
    #[cfg_attr(doc, doc = "Return a submission for changes.")]
    Rework {
        #[cfg_attr(doc, doc = "ID of the report under review.")]
        report_id: String,
        #[cfg_attr(doc, doc = "Required description of requested changes.")]
        feedback: String,
    },
    #[cfg_attr(doc, doc = "Finish without review when allowed.")]
    Complete {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional decision note.")]
        comment: Option<String>,
    },
    #[cfg_attr(doc, doc = "Withdraw a pending submission.")]
    WithdrawReview {
        #[cfg_attr(doc, doc = "Required explanation recorded in history.")]
        reason: String,
    },
    #[cfg_attr(doc, doc = "Stop execution and return to planning.")]
    ReturnToPlan {
        #[cfg_attr(doc, doc = "Required explanation recorded in history.")]
        reason: String,
    },
    #[cfg_attr(doc, doc = "Close as cancelled.")]
    Cancel {
        #[cfg_attr(doc, doc = "Required explanation recorded in history.")]
        reason: String,
    },
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Reason execution cannot proceed.")]
pub enum Obstacle {
    #[cfg_attr(doc, doc = "Request information from a participant.")]
    InputRequired {
        #[cfg_attr(doc, doc = "Question to answer.")]
        question: String,
    },
    #[cfg_attr(doc, doc = "Wait for an external condition.")]
    External {
        #[cfg_attr(doc, doc = "Explanation of the obstacle.")]
        reason: String,
        #[cfg_attr(doc, doc = "Observable condition for resolution.")]
        resolution_condition: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(
    doc,
    doc = "Manage one obstacle. Resolving the last blocker still requires explicit resume."
)]
pub enum Blocker {
    #[cfg_attr(doc, doc = "Open a new obstacle.")]
    Create {
        #[cfg_attr(doc, doc = "Question or external condition.")]
        blocker: Obstacle,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional prior blocker to follow up.")]
        previous_blocker_id: Option<String>,
    },
    #[cfg_attr(doc, doc = "Add an answer.")]
    Answer {
        #[cfg_attr(doc, doc = "Stable blocker ID within this task.")]
        blocker_id: String,
        #[cfg_attr(doc, doc = "Answer text.")]
        body: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Also resolve the obstacle, false by default.")]
        resolve: bool,
    },
    #[cfg_attr(doc, doc = "Mark the obstacle resolved.")]
    Resolve {
        #[cfg_attr(doc, doc = "Stable blocker ID within this task.")]
        blocker_id: String,
        #[cfg_attr(doc, doc = "Explanation of the resolution.")]
        resolution: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Task event. Only progress takes an expected version.")]
pub enum Activity {
    #[cfg_attr(doc, doc = "Append a comment without advancing the task version.")]
    Comment {
        #[cfg_attr(doc, doc = "Comment text.")]
        body: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Live supporting links, empty by default.")]
        materials: Vec<Material>,
    },
    #[cfg_attr(doc, doc = "Record progress and advance the task version.")]
    Progress {
        #[cfg_attr(doc, doc = "Work accomplished.")]
        summary: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional planned continuation.")]
        next_step: Option<String>,
        #[cfg_attr(doc, doc = "Current task version from the card or plan.")]
        expected_version: i64,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Live supporting links, empty by default.")]
        materials: Vec<Material>,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Origin of a project reference.")]
pub enum Source {
    #[cfg_attr(doc, doc = "Link from a task.")]
    Work {
        #[cfg_attr(doc, doc = "Source task number.")]
        item: i64,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Destination of a project reference.")]
pub enum Target {
    #[cfg_attr(doc, doc = "Link to a document.")]
    Knowledge {
        #[cfg_attr(doc, doc = "Readable document key.")]
        key: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Edit a task reference independently of the plan.")]
pub enum Relation {
    #[cfg_attr(doc, doc = "Create a reference if absent.")]
    Add {
        #[cfg_attr(doc, doc = "Originating task.")]
        from: Source,
        #[cfg_attr(doc, doc = "Referenced document.")]
        to: Target,
        #[cfg_attr(doc, doc = "Relationship semantics.")]
        kind: Kind,
    },
    #[cfg_attr(doc, doc = "Delete by stable link ID.")]
    Remove {
        #[cfg_attr(doc, doc = "ID returned when adding or listing references.")]
        relation_id: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Calendar filter for task discovery.")]
pub enum Schedule {
    #[cfg_attr(doc, doc = "Filter by date range.")]
    Period {
        #[cfg_attr(doc, doc = "Inclusive start date in YYYY-MM-DD form.")]
        from: String,
        #[cfg_attr(doc, doc = "Exclusive end date.")]
        to: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Restrict to epics, false by default.")]
        epics_only: bool,
    },
    #[cfg_attr(doc, doc = "Tasks without a planned start date.")]
    Unscheduled {
        #[serde(default)]
        #[cfg_attr(doc, doc = "Restrict to epics, false by default.")]
        epics_only: bool,
    },
    #[cfg_attr(doc, doc = "Select an epic bucket using the default sort.")]
    Epics {
        #[serde(deserialize_with = "required")]
        #[schemars(required, extend("type" = ["string", "null"]))]
        #[cfg_attr(doc, doc = "YYYY-MM month or None for unscheduled epics.")]
        month: Option<String>,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(
    doc,
    doc = "Select one [WorkView] per request. Page cursors belong to the exact query and scope."
)]
pub enum Read {
    #[cfg_attr(doc, doc = "Compact state and optional recent events.")]
    Card {
        /// Omit for a plain card. For history request 1–10 events, newest first.
        #[schemars(range(min = 1, max = 10))]
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize")]
        recent_activity: Option<usize>,
    },
    #[cfg_attr(doc, doc = "Full definition including order counters.")]
    Plan,
    #[cfg_attr(doc, doc = "One obstacle.")]
    Blocker {
        #[cfg_attr(doc, doc = "Stable blocker ID within this task.")]
        blocker_id: String,
    },
    #[cfg_attr(doc, doc = "Evidence and optional review.")]
    Report {
        #[cfg_attr(doc, doc = "Saved report identifier.")]
        report_id: String,
    },
    #[cfg_attr(doc, doc = "Latest evidence pointer. Inspect current before reuse.")]
    CurrentReport,
    #[cfg_attr(doc, doc = "Answers to one obstacle.")]
    BlockerAnswers {
        #[cfg_attr(doc, doc = "Stable blocker ID within this task.")]
        blocker_id: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Events newest first.")]
    Activity {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Restrict to a particular execution cycle, omitted for all cycles."
        )]
        cycle_id: Option<String>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Report summaries newest first.")]
    Reports {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Restrict to a particular execution cycle, omitted for all cycles."
        )]
        cycle_id: Option<String>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Obstacles newest first.")]
    Blockers {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Restrict to a particular execution cycle, omitted for all cycles."
        )]
        cycle_id: Option<String>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Prerequisite tasks.")]
    Dependencies {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Tasks depending on this one.")]
    Dependents {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Active outgoing Knowledge links.")]
    References {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Direct subtasks.")]
    Children {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(
            doc,
            doc = "Opaque next_cursor from the preceding page, None to start."
        )]
        after: Option<String>,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Type of task to document relation.")]
pub enum Kind {
    #[cfg_attr(doc, doc = "Task references Knowledge.")]
    References,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "One selector in a batch of one to ten task reads.")]
pub struct Request {
    #[schemars(range(min = 1))]
    #[cfg_attr(doc, doc = "Project-local task number starting at one.")]
    pub item: i64,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Read")]
    #[cfg_attr(doc, doc = "Omit for a compact card.")]
    pub read: Option<Read>,
}
#[derive(Serialize, Deserialize, JsonSchema, Default, PartialEq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Ordering for task discovery.")]
pub enum Sort {
    #[default]
    #[cfg_attr(doc, doc = "Most recently updated first, the default.")]
    UpdatedDesc,
    #[cfg_attr(doc, doc = "Latest activity first.")]
    ActivityDesc,
    #[cfg_attr(doc, doc = "Newest tasks first.")]
    CreatedDesc,
    #[cfg_attr(doc, doc = "Highest priority first.")]
    PriorityDesc,
    #[cfg_attr(doc, doc = "Sibling order for a selected parent group.")]
    Manual,
}
#[derive(Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Task filters. Default selects active tasks ordered by update time."
)]
pub struct Find {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        doc,
        doc = "None for any actor, Some(None) for unassigned, otherwise a specific actor."
    )]
    pub assignee_user_id: Option<Option<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Optional literal search text.")]
    pub query: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    #[cfg_attr(doc, doc = "Optional list of allowed lifecycle names.")]
    pub statuses: Option<Vec<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<Priority>")]
    #[cfg_attr(doc, doc = "Match any supplied priority.")]
    pub priorities: Option<Vec<Priority>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    #[cfg_attr(doc, doc = "Require every listed label.")]
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    #[cfg_attr(doc, doc = "True selects archived tasks only.")]
    pub archived: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        doc,
        doc = "None for all groups, Some(None) for root, otherwise a specific parent."
    )]
    pub parent: Option<Option<i64>>,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Result order, updated first by default.")]
    pub sort: Sort,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Schedule")]
    #[cfg_attr(doc, doc = "Optional calendar filter.")]
    pub schedule: Option<Schedule>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "usize", transform = crate::pagination::work_limit_schema)]
    #[cfg_attr(doc, doc = "Page size from 1 to 100, default 20.")]
    pub limit: Option<usize>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(
        doc,
        doc = "Opaque next_cursor from the preceding page, None to start."
    )]
    pub after: Option<String>,
}
// Keep the positional representation used by command digests. This is
// independent of the named request objects accepted by the adapters.
fn versioned<S: serde::Serializer, A: Serialize>(
    item: &i64,
    version: &i64,
    action: &A,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    (item, version, action).serialize(serializer)
}
fn activity<S: serde::Serializer>(
    item: &i64,
    action: &Activity,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    (item, action).serialize(serializer)
}

#[derive(Serialize)]
/// Work command for [crate::Command::Work]. Requires project write access. Use the task version independently of group order counters.
pub enum Mutation {
    /// Allocate the next project-local number.
    Create(Create),
    #[serde(serialize_with = "versioned")]
    /// Edit definition, relationships or ordering.
    Plan {
        /// Project-local task number starting at one.
        item: i64,
        /// Current task version from the card or plan.
        expected_version: i64,
        /// Selected planning operation.
        action: Plan,
    },
    #[serde(serialize_with = "versioned")]
    /// Change lifecycle or record evidence.
    Execute {
        /// Project-local task number starting at one.
        item: i64,
        /// Current task version from the card or plan.
        expected_version: i64,
        /// Selected execution operation.
        action: Execute,
    },
    #[serde(serialize_with = "versioned")]
    /// Open, answer or resolve an obstacle.
    Blocker {
        /// Project-local task number starting at one.
        item: i64,
        /// Current task version from the card or plan.
        expected_version: i64,
        /// Selected blocker operation.
        action: Blocker,
    },
    #[serde(serialize_with = "activity")]
    /// Append a comment or record versioned progress.
    Activity {
        /// Project-local task number starting at one.
        item: i64,
        /// Only [Activity::Progress] carries a version.
        action: Activity,
    },
    #[serde(serialize_with = "versioned")]
    /// Archive or return a task.
    Archive {
        /// Project-local task number starting at one.
        item: i64,
        /// Current task version from the card or plan.
        expected_version: i64,
        /// Desired archive state.
        action: Archive,
    },
    /// Add or remove a Knowledge reference.
    Relation(Relation),
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outcome {
    pub state: String,
    pub report_id: Option<String>,
    pub report_current: Option<bool>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Default))]
pub(crate) struct Task<Reason = Value> {
    pub item: i64,
    pub attention: Vec<Reason>,
    pub title: String,
    pub parent: Option<i64>,
    pub description: Option<String>,
    pub expected_outcome: Option<String>,
    pub acceptance_criteria: Vec<String>,
    pub labels: Vec<String>,
    pub priority: Option<Priority>,
    pub planned_start_date: Option<String>,
    pub planned_duration_hours: Option<i64>,
    pub requires_review: bool,
    pub is_epic: bool,
    pub version: i64,
    pub basis_version: i64,
    pub outcome_version: i64,
    pub status: String,
    pub resume_stage: Option<String>,
    pub cycle_id: String,
    pub result: Option<Outcome>,
    pub assignee_user_id: Option<String>,
    pub archived_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}
