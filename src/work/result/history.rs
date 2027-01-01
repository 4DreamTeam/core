//! Decode the existing history format only after recursive access filtering.
use super::*;

/// Immutable authorized history record. Field access dereferences to T.
/// Serialization retains the original **redacted** field order even when the
/// CLI reads data written with a different serde_json feature set.
#[derive(Debug)]
pub struct Stored<T> {
    data: T,
    wire: Value,
}
impl<T> std::ops::Deref for Stored<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}
impl<T> Stored<T> {
    /// Consume the record for ownership of its typed fields.
    pub fn into_inner(self) -> T {
        self.data
    }
}
impl<T: serde::de::DeserializeOwned> Stored<T> {
    pub(in crate::work) fn parse(wire: Value) -> Result<Self> {
        Ok(Self {
            data: T::deserialize(&wire)?,
            wire,
        })
    }
}
impl<T> Serialize for Stored<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.wire.serialize(s)
    }
}

/// Report materials capture historical Knowledge identity at save time.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SavedMaterial {
    /// Access revoked. No key, label or identity survives.
    Unavailable,
    /// Document revision at report time.
    Knowledge {
        /// Document key at save time.
        key: String,
        /// Optional author caption.
        label: Option<String>,
        /// Stable document identity.
        record_id: String,
        /// Document revision including metadata.
        version: i64,
        /// Text revision for Engine::knowledge_revision.
        text_version: i64,
    },
    /// Related task in this project.
    Work {
        /// Task number.
        item: i64,
        /// Author caption if supplied.
        label: Option<String>,
    },
    /// External evidence.
    Url {
        /// Address as supplied.
        url: String,
        /// Author caption if supplied.
        label: Option<String>,
    },
}

/// Materials in activity are live references, without saved revisions.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActivityMaterial {
    /// Hidden document.
    Unavailable,
    /// Visible document.
    Knowledge {
        /// Document key.
        key: String,
        /// Optional caption.
        label: Option<String>,
    },
    /// Project task.
    Work {
        /// Task number.
        item: i64,
        /// Optional caption.
        label: Option<String>,
    },
    /// External link.
    Url {
        /// Address.
        url: String,
        /// Optional caption.
        label: Option<String>,
    },
}

/// Decision in a report listing.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Accepted.
    Accept,
    /// Changes requested.
    Rework,
}

/// Full review including its author and time.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Review {
    /// Approval.
    Accept {
        /// Reviewed report.
        report_id: String,
        /// Reviewer.
        actor_id: String,
        /// Unix milliseconds.
        at: i64,
        /// Optional explanation.
        comment: Option<String>,
    },
    /// Request for changes.
    Rework {
        /// Reviewed report.
        report_id: String,
        /// Reviewer.
        actor_id: String,
        /// Unix milliseconds.
        at: i64,
        /// Requested changes.
        feedback: String,
    },
}

/// Source of an open or resolved obstacle.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Condition {
    /// Manual question.
    InputRequired {
        /// Prompt for the user.
        question: String,
    },
    /// External condition.
    External {
        /// Explanation.
        reason: String,
        /// What must change.
        resolution_condition: String,
    },
    /// Automatically managed prerequisite.
    Dependency {
        /// Prerequisite task number.
        depends_on: i64,
    },
}

/// Why a blocker was closed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolution {
    /// Resolving actor.
    pub actor_id: String,
    /// Unix milliseconds.
    pub at: i64,
    /// Manual explanation or dependency cause.
    pub reason: String,
    /// Present only when cancellation closed the blocker.
    #[serde(rename = "type")]
    pub cancellation: Option<Cancellation>,
}

/// Closure marker.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cancellation {
    /// Parent task cancelled.
    TaskCancelled,
}
/// Full saved evidence with current authorization.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedReport {
    /// Stable report identifier.
    pub report_id: String,
    /// Execution cycle at creation.
    pub cycle_id: String,
    /// Unix time in milliseconds.
    pub at: i64,
    /// Acting user identifier.
    pub actor_id: String,
    /// Task version at the time of the event.
    pub version: i64,
    /// Revision of the inputs governing report validity.
    pub basis_version: i64,
    /// Full saved result.
    pub result: String,
    /// Saved checks and evidence.
    pub verification: String,
    /// Evidence in submission order.
    pub materials: Vec<SavedMaterial>,
    /// Review if decided.
    pub review: Option<Review>,
    /// Whether this is the current report on the current basis.
    pub current: bool,
}
/// Short report listing without materials.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    /// Stable report identifier.
    pub report_id: String,
    /// Execution cycle at creation.
    pub cycle_id: String,
    /// Unix time in milliseconds.
    pub at: i64,
    /// Acting user identifier.
    pub actor_id: String,
    /// Task version at the time of the event.
    pub version: i64,
    /// Revision of the inputs governing report validity.
    pub basis_version: i64,
    /// Decision kind if reviewed.
    pub decision: Option<Decision>,
    /// First 240 Unicode scalar values of the result.
    pub summary: String,
    /// Whether this is the current report on the current basis.
    pub current: bool,
}
/// Answer to an input request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Answer text.
    pub body: String,
    /// Unix time in milliseconds.
    pub at: i64,
    /// Acting user identifier.
    pub actor_id: String,
    /// Stable answer identifier.
    pub answer_id: String,
    /// Whether this answer closed the blocker.
    pub resolved: bool,
}
/// Blocker and its optional resolution.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockerRecord {
    /// Stable blocker identifier.
    pub blocker_id: String,
    /// Earlier related blocker if any.
    pub previous_blocker_id: Option<String>,
    /// Execution cycle at creation.
    pub cycle_id: String,
    /// Acting user identifier.
    pub actor_id: String,
    /// Unix time in milliseconds.
    pub at: i64,
    /// Original condition.
    #[serde(flatten)]
    pub obstacle: Condition,
    /// Closure record if resolved.
    pub resolution: Option<Resolution>,
}
/// Historical task event with counters at event time.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Unique event identifier.
    pub id: String,
    /// Task-local event sequence.
    pub seq: i64,
    /// Unix time in milliseconds.
    pub at: i64,
    /// Execution cycle at creation.
    pub cycle_id: String,
    /// Acting user identifier.
    pub actor_id: String,
    /// Task version at the time of the event.
    pub version: i64,
    /// Revision of the inputs governing report validity.
    pub basis_version: i64,
    /// Revision visible to dependents.
    pub outcome_version: i64,
    /// Event kind and visible details.
    #[serde(flatten)]
    pub details: EventDetails,
}
/// A change to the task definition or ordering.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanChange {
    /// New basis only when the edit invalidated the previous one.
    pub new_basis_version: Option<i64>,
    /// Original operation including explicit clears.
    #[serde(flatten)]
    pub operation: Plan,
}

/// Link visibility at read time.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LinkEvent {
    /// Hidden document.
    Unavailable,
    /// Authorized relationship.
    Knowledge {
        /// Document key.
        key: String,
        /// Identity of this occurrence.
        relation_id: String,
    },
}

/// Manual or automatic blocker creation.
#[derive(Debug, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Opened {
    /// Added by dependency synchronization.
    Automatic {
        /// New blocker.
        blocker_id: String,
        /// Required task.
        depends_on: i64,
    },
    /// Opened explicitly.
    Manual {
        /// New blocker.
        blocker_id: String,
        /// Question or external condition.
        blocker: Obstacle,
        /// Related prior blocker if supplied.
        previous_blocker_id: Option<String>,
    },
}

/// Automatic resolution cause.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Prerequisite finished.
    DependencyDone,
    /// Edge removed.
    DependencyRemoved,
}

/// Manual or automatic resolution.
#[derive(Debug, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Closed {
    /// Dependency synchronization.
    Automatic {
        /// Closed blocker.
        blocker_id: String,
        /// Triggering change.
        cause: Cause,
    },
    /// Explicit resolution.
    Manual {
        /// Closed blocker.
        blocker_id: String,
        /// Explanation.
        resolution: String,
    },
}

/// Visible event payload, distinguished by the stored event name.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "event",
    content = "details",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EventDetails {
    /// Initial task configuration.
    Created {
        /// Initial parent if any.
        parent: Option<i64>,
        /// Initial assignment if any.
        assignee_user_id: Option<String>,
        /// Initial review policy.
        requires_review: bool,
    },
    /// Task archived.
    Archived {},
    /// Task restored.
    Restored {},
    /// Definition changed.
    Updated(Box<PlanChange>),
    /// Assignment changed.
    AssigneeChanged(Box<PlanChange>),
    /// Sibling order changed.
    Moved(Box<PlanChange>),
    /// Epic order changed.
    EpicMoved(Box<PlanChange>),
    /// Dependency added or removed.
    DependencyChanged(Box<PlanChange>),
    /// Upstream result changed.
    BasisChanged {
        /// Originating task.
        source_item: i64,
        /// New revision.
        new_basis_version: i64,
    },
    /// Execution began or resumed.
    Started {
        /// Optional reason, required on reopen.
        reason: Option<String>,
    },
    /// Report saved.
    Reported {
        /// Saved report.
        report_id: String,
    },
    /// Report sent for review.
    Submitted {
        /// Submitted report.
        report_id: String,
    },
    /// Approval recorded.
    Accepted(Review),
    /// Changes requested.
    Rework(Review),
    /// Completed directly.
    Completed {
        /// Optional completion note.
        comment: Option<String>,
    },
    /// Submission recalled.
    ReviewWithdrawn {
        /// Explanation.
        reason: String,
    },
    /// Planning resumed.
    ReturnedToPlan {
        /// Explanation.
        reason: String,
    },
    /// Task cancelled.
    Cancelled {
        /// Explanation.
        reason: String,
    },
    /// Blocker opened.
    BlockerCreated(Opened),
    /// Blocker closed.
    BlockerResolved(Closed),
    /// Answer recorded.
    BlockerAnswered {
        /// Question identifier.
        blocker_id: String,
        /// Response.
        body: String,
        /// Whether the answer closed the blocker.
        resolve: bool,
    },
    /// Document linked.
    Linked(LinkEvent),
    /// Document detached.
    Unlinked(LinkEvent),
    /// Comment without version bump.
    Comment {
        /// Comment text.
        body: String,
        /// Visible links and placeholders.
        materials: Vec<ActivityMaterial>,
    },
    /// Progress update.
    Progress {
        /// Progress text.
        summary: String,
        /// Optional suggested continuation.
        next_step: Option<String>,
        /// Version before update.
        expected_version: i64,
        /// Visible links and placeholders.
        materials: Vec<ActivityMaterial>,
    },
}
