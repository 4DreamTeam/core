//! Safe errors for applications, trusted host callbacks and protocol adapters.
use serde::Serialize;

/// The counter to refresh after a stale write. Order counters are independent of task versions.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VersionTarget {
    /// Shared project revision.
    Project,
    /// Knowledge document state.
    Document,
    /// Parent-child relationship.
    Edge,
    /// Work item.
    Task,
    /// First conflicting sibling group.
    Order,
    /// Project-wide epic sequence.
    EpicOrder,
}

pub(crate) fn expect_version(target: VersionTarget, actual: i64, expected: i64) -> Result<()> {
    if actual != expected {
        return Err(Error::conflict(actual, target));
    }
    Ok(())
}

/// Broad action category. Match the code for more specific recovery.
#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Missing or restricted resource, identity or permission.
    Access,
    /// Refresh state or reconcile a command.
    Conflict,
    /// Check arguments, invariants or the operation.
    Invalid,
    /// Retry unchanged with bounded backoff.
    Temporary,
    /// Investigate storage before continuing.
    Storage,
}

/// Safe wire representation of a whole-call error. Row failures have their own types.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    /// Stable machine-readable name.
    pub code: String,
    /// Recovery category.
    pub kind: Kind,
    /// Whether an unchanged request may be retried automatically.
    pub retryable: bool,
    /// Observed counter, only for a visible version conflict with a known value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<i64>,
    /// Counter for current_version, present exactly when the version is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_target: Option<VersionTarget>,
}

/// A Core call or host callback result.
pub type Result<T> = std::result::Result<T, Error>;

/// A classified rejection. Formatting and the standard error chain expose no diagnostics.
/// Preserve this value when propagating a failure. Log private context separately.
///
/// ```
/// use fourdt_core::{Engine, Result, error::Kind};
/// async fn version(engine: &Engine) -> Result<i64> {
///     Ok(engine.project().await?.version)
/// }
/// let err = fourdt_core::input::json(b"{").unwrap_err();
/// assert_eq!(err.kind(), Kind::Invalid);
/// assert_eq!(err.code(), "invalid_input");
/// assert!(!err.retryable());
/// ```
#[derive(Debug)]
pub struct Error {
    failure: Failure,
    host: bool,
}

impl Error {
    /// Reject a host operation without publishing its diagnostic. The wire fallback
    /// is invalid_request. Return an existing Core error unchanged to preserve it.
    pub fn host() -> Self {
        Self {
            host: true,
            ..Self::from_code("invalid_request")
        }
    }
    /// True for a private host failure created with [Self::host].
    pub fn is_host(&self) -> bool {
        self.host
    }
    /// Stable snake_case code for programmatic decisions.
    pub fn code(&self) -> &str {
        &self.failure.code
    }
    /// Recovery category.
    pub fn kind(&self) -> Kind {
        self.failure.kind
    }
    /// Only temporary failures permit automatic retry. Preserve the mutation ID and arguments.
    pub fn retryable(&self) -> bool {
        self.failure.retryable
    }
    /// Observed version if known and visible. Reread before preparing a revised command.
    pub fn current_version(&self) -> Option<i64> {
        self.failure.current_version
    }
    /// The counter associated with [Self::current_version].
    pub fn version_target(&self) -> Option<VersionTarget> {
        self.failure.version_target
    }

    pub(crate) fn conflict(version: i64, target: VersionTarget) -> Self {
        let mut e = Self::from_code(match target {
            VersionTarget::Order => "order_conflict",
            VersionTarget::EpicOrder => "epic_order_conflict",
            _ => "version_conflict",
        });
        e.failure.current_version = Some(version);
        e.failure.version_target = Some(target);
        e
    }

    /// Select a public refusal explicitly, e.g. `Error::from_code("permission_denied")`.
    /// Unknown codes become invalid_request. Never pass diagnostic text here.
    pub fn from_code(code: &str) -> Self {
        let kind = match code {
            "resource_unavailable"
            | "untrusted_project"
            | "permission_denied"
            | "origin_denied"
            | "invalid_session"
            | "reauth_required"
            | "domain_denied"
            | "invalid_invitation" => Kind::Access,
            "version_conflict"
            | "idempotency_conflict"
            | "order_conflict"
            | "epic_order_conflict"
            | "stale_plan"
            | "stale_client"
            | "state_conflict"
            | "mutation_reserved"
            | "already_exists"
            | "invalid_cursor"
            | "stale_preview"
            | "initialization_conflict" => Kind::Conflict,
            "storage_busy" | "storage_unavailable" | "preferences_unavailable" | "rate_limited" => {
                Kind::Temporary
            }
            "storage_error"
            | "file_error"
            | "file_unavailable"
            | "database_unavailable"
            | "wrong_host"
            | "unsupported_schema"
            | "sqlite_integrity_error"
            | "foreign_key_error" => Kind::Storage,
            "ambiguous_heading"
            | "ancestor_closed"
            | "archive_children_first"
            | "archive_confirmation_required"
            | "archive_declined"
            | "automatic_blocker"
            | "backup_checksum_mismatch"
            | "backup_row_too_large"
            | "blocker_not_open"
            | "blocker_unavailable"
            | "body_and_patch"
            | "body_range_out_of_bounds"
            | "bundle_too_large"
            | "cascade_confirmation_required"
            | "cycle"
            | "cyclic_bundle"
            | "database_occupied"
            | "destination_exists"
            | "duplicate_bundle_key"
            | "duplicate_bundle_link"
            | "duplicate_parameter"
            | "duplicate_resolution"
            | "duplicate_target"
            | "duplicate_work_read"
            | "empty_change"
            | "empty_patch"
            | "expected_1_to_10_requests"
            | "expected_1_to_10_unique_ids"
            | "expected_backup_file"
            | "heading_not_found"
            | "incomplete_task_history"
            | "invalid_active_edge"
            | "invalid_activity_limit"
            | "invalid_anchor"
            | "invalid_answer"
            | "invalid_archive_event"
            | "invalid_archive_receipt"
            | "invalid_assignee"
            | "invalid_backup"
            | "invalid_backup_line"
            | "invalid_backup_table"
            | "invalid_backup_value"
            | "invalid_backup_width"
            | "invalid_basis_change"
            | "invalid_batch"
            | "invalid_blocker"
            | "invalid_blocker_event"
            | "invalid_blocker_id"
            | "invalid_blocker_resolution"
            | "invalid_body"
            | "invalid_brief"
            | "invalid_bundle_link"
            | "invalid_comment"
            | "invalid_create_effects"
            | "invalid_criteria"
            | "invalid_current_cycle"
            | "invalid_cycle"
            | "invalid_cycle_outcome"
            | "invalid_cycle_start"
            | "invalid_database"
            | "project_not_found"
            | "invalid_config"
            | "invalid_date"
            | "invalid_decision"
            | "invalid_dependency_batch"
            | "invalid_dependency_blocker"
            | "invalid_dependency_resolution"
            | "invalid_duration"
            | "invalid_epic_sort"
            | "invalid_event"
            | "invalid_event_counters"
            | "invalid_event_cycle"
            | "invalid_event_version"
            | "invalid_form"
            | "invalid_graph"
            | "invalid_history_json"
            | "invalid_important_knowledge"
            | "invalid_initial_project"
            | "invalid_input"
            | "invalid_installation"
            | "invalid_item"
            | "invalid_key"
            | "invalid_knowledge_binding"
            | "invalid_knowledge_history"
            | "invalid_knowledge_revision"
            | "invalid_knowledge_sequence"
            | "invalid_label"
            | "invalid_labels"
            | "invalid_language"
            | "invalid_limit"
            | "invalid_materials"
            | "invalid_mutation_id"
            | "invalid_name"
            | "invalid_numbering"
            | "invalid_offset"
            | "invalid_orders"
            | "invalid_parent"
            | "invalid_parents"
            | "invalid_patch"
            | "invalid_path"
            | "invalid_period"
            | "invalid_phrase"
            | "invalid_previous_blocker"
            | "invalid_priorities"
            | "invalid_project_archive"
            | "invalid_project_binding"
            | "invalid_project_bindings"
            | "invalid_project_change"
            | "invalid_project_history"
            | "invalid_project_origin"
            | "invalid_project_receipt"
            | "invalid_project_restore"
            | "invalid_progress"
            | "unmatched_history"
            | "invalid_projection"
            | "invalid_query"
            | "invalid_range"
            | "invalid_reason"
            | "invalid_receipt"
            | "invalid_receipt_result"
            | "invalid_reopening"
            | "invalid_report"
            | "invalid_report_binding"
            | "invalid_report_boundary"
            | "invalid_report_event"
            | "invalid_report_materials"
            | "invalid_report_order"
            | "invalid_report_snapshot"
            | "invalid_representation"
            | "invalid_request"
            | "invalid_resolution"
            | "invalid_review_decision"
            | "invalid_review_rule"
            | "invalid_revision"
            | "invalid_sections"
            | "invalid_standalone_binding"
            | "invalid_status"
            | "invalid_submission"
            | "invalid_summary"
            | "invalid_tag"
            | "invalid_task_creation"
            | "invalid_task_outcome"
            | "invalid_term"
            | "invalid_term_count"
            | "invalid_text"
            | "invalid_title"
            | "invalid_transition"
            | "invalid_transition_text"
            | "invalid_url"
            | "invalid_user_instructions"
            | "invalid_version"
            | "invalid_work_transition"
            | "key_exists"
            | "knowledge_cycle"
            | "knowledge_search_mismatch"
            | "knowledge_snapshot_mismatch"
            | "method_not_allowed"
            | "missing_answer"
            | "missing_backup"
            | "missing_basis_change"
            | "missing_blocker"
            | "missing_creation"
            | "missing_file"
            | "missing_identity_guard"
            | "missing_knowledge_snapshot"
            | "missing_prior_state"
            | "missing_project_history"
            | "missing_project_receipt"
            | "missing_report"
            | "missing_report_at_version"
            | "missing_revision_event"
            | "missing_task_creation"
            | "no_home"
            | "no_parent"
            | "not_epic"
            | "not_question"
            | "open_blockers"
            | "pagination_requires_view"
            | "parent_required"
            | "patch_ambiguous"
            | "patch_not_found"
            | "reason_required"
            | "report_evidence_mismatch"
            | "request_too_large"
            | "resolution_required"
            | "response_too_large"
            | "restore_failed"
            | "restore_requires_empty_database"
            | "review_required"
            | "task_archived"
            | "task_closed"
            | "task_not_closed"
            | "task_number_gap"
            | "task_snapshot_mismatch"
            | "too_many_tags"
            | "trailing_backup_data"
            | "unexpected_blocker_resolution"
            | "unexpected_resolution"
            | "unfinished_children"
            | "unknown_task"
            | "unmet_dependencies"
            | "unresolved_blocker"
            | "unsupported_backup"
            | "unsupported_bundle_version"
            | "unsupported_media_type"
            | "view_and_body"
            | "work_attention_mismatch"
            | "work_cycle"
            | "work_search_mismatch" => Kind::Invalid,

            _ => return Self::classified("invalid_request", Kind::Invalid),
        };
        Self::classified(code, kind)
    }
    fn classified(code: &str, kind: Kind) -> Self {
        Self {
            host: false,
            failure: Failure {
                code: code.into(),
                kind,
                retryable: kind == Kind::Temporary,
                current_version: None,
                version_target: None,
            },
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for Error {}
impl From<&Error> for Failure {
    fn from(error: &Error) -> Self {
        error.failure.clone()
    }
}
impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        Self::from_code(match err {
            sqlx::Error::RowNotFound => "resource_unavailable",
            sqlx::Error::Database(db) if db.is_unique_violation() => "already_exists",
            sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut => "storage_unavailable",
            sqlx::Error::Database(db)
                if matches!(
                    db.code().as_deref(),
                    Some("40001" | "40P01" | "55P03" | "5" | "6")
                ) =>
            {
                "storage_busy"
            }
            _ => "storage_error",
        })
    }
}
impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::from_code("file_unavailable"),
            // An OS collision is a storage failure. A rejected destination argument is invalid.
            std::io::ErrorKind::AlreadyExists => {
                Self::classified("destination_exists", Kind::Storage)
            }
            _ => Self::from_code("file_error"),
        }
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::from_code("invalid_request")
    }
}
impl From<uuid::Error> for Error {
    fn from(_: uuid::Error) -> Self {
        Self::from_code("invalid_request")
    }
}

impl From<serde::de::value::Error> for Error {
    fn from(_: serde::de::value::Error) -> Self {
        Self::from_code("invalid_request")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn private_diagnostics_cannot_select_a_public_code() {
        fn standard<T: std::error::Error + Send + Sync + 'static>() {}
        standard::<Error>();
        for marker in [
            "storage_busy",
            "version_conflict",
            "private_marker postgres://db",
        ] {
            let e = Error::from(sqlx::Error::Protocol(marker.into()));
            assert_eq!(
                (e.code(), e.kind(), e.retryable()),
                ("storage_error", Kind::Storage, false)
            );
            assert_eq!((e.current_version(), e.version_target()), (None, None));
            assert!(!format!("{e} {e:?}").contains(marker));
            assert!(std::error::Error::source(&e).is_none());
        }
        let unknown = Error::from_code("private_marker");
        assert_eq!(unknown.code(), "invalid_request");
        assert!(!unknown.is_host());
        assert!(Error::host().is_host());
    }

    #[test]
    fn driver_diagnostics_stay_private() {
        for (driver, code, kind, retryable) in [
            (
                sqlx::Error::PoolTimedOut,
                "storage_unavailable",
                "temporary",
                true,
            ),
            (
                sqlx::Error::Protocol("private driver details".into()),
                "storage_error",
                "storage",
                false,
            ),
        ] {
            let error = Error::from(driver);
            assert_eq!(
                json!(Failure::from(&error)),
                json!({"code":code,"kind":kind,"retryable":retryable})
            );
        }
    }
}
