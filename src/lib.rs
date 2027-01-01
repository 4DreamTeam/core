//! Project-scoped operations shared by Standalone and embedded hosts.
//!
//! * Local applications use [Engine::init] or [Engine::open] with [Database].
//! * Trusted hosts supply [Policy], scope requests with [Core::scope] and
//!   persist [Receipt] atomically via [Core::mutate_with] and [Journal].
//! * The optional `web-api` profile adds Axum. `standalone` adds maintenance,
//!   CLI and MCP. `web` embeds the local Web application.
//!
//! Use [Error] and [Result] for public errors and [input::json] before [input::parse]
//! at an untrusted JSON boundary. The source tree includes `docs/RUST.md` for
//! host permissions and `docs/HTTP.md` for request and response fields.
//!
//! Input types use doc-only field descriptions where Schemars would otherwise
//! copy Rust-specific guidance into the published adapter schemas.
/// Project snapshot identifier. Independent of package and backup versions.
pub const SNAPSHOT_FORMAT: &str = "fourdt.project/8";
#[macro_use]
mod checks;
mod checksum;
pub mod contracts;
pub mod error;
pub use error::{Error, Result};
mod graph;
mod host;
pub mod input;
#[path = "maintenance/doctor.rs"]
mod integrity;
pub use integrity::ProjectReport;
pub mod knowledge;
mod layout;
#[cfg(feature = "standalone")]
pub mod maintenance;
mod markdown;
mod pagination;
pub mod project;
pub mod search;
pub use pagination::Page;
mod storage;
mod time;
mod transaction;
pub(crate) use transaction::Requirements;
pub use transaction::{Document, EdgeChange, Effects, Journal, Receipt};
#[cfg(feature = "web-api")]
pub mod web_api;
pub mod work;

pub use host::{Core, Decision, ExecutionContext, Grants, Permission, Policy};
pub use project::{ImportantKnowledge, Project, ProjectPatch};

use serde::Serialize;
mod mutation;
pub use mutation::*;
use std::sync::Arc;
pub use storage::Database;
use storage::{Storage, Tx};

#[derive(Clone)]
/// An owner or a single authenticated project scope. Each call checks current rights in a new transaction.
pub struct Engine {
    store: Storage,
    scope: ExecutionContext,
    policy: Arc<dyn Policy>,
}

#[derive(Serialize)]
/// One atomic write for [Engine::mutate] or [Core::mutate_with]. Its serialization contributes to retry identity.
pub enum Command {
    /// Apply selected Project fields with [Permission::ManageProject]. Identical values preserve the revision.
    UpdateProject {
        /// Expected shared Project version from the latest read.
        version: i64,
        /// History note, empty when omitted by the owner.
        reason: String,
        /// Only supplied fields participate.
        patch: ProjectPatch,
    },
    /// Restore Project fields after preview. Requires project management and access to referenced documents.
    RestoreProject {
        /// Expected shared Project version from the latest read.
        version: i64,
        /// History note, empty when omitted by the owner.
        reason: String,
        /// Historical Project version selected for restoration.
        source: i64,
        /// Opaque token from [Engine::project_restore_preview].
        token: String,
        /// Consent to reactivate archived pins required by this revision.
        return_archived: bool,
    },
    /// Edit documents, links or imported content.
    Knowledge(knowledge::Mutation),
    /// Edit tasks, execution history or references.
    Work(work::Mutation),
}

fn valid_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains('\0')
}
fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 80
        && k.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}
fn check_batch<T: PartialEq>(ids: &[T]) -> Result<()> {
    ensure!(
        (1..=10).contains(&ids.len())
            && ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id)),
        "expected_1_to_10_unique_ids"
    );
    Ok(())
}

impl Engine {
    async fn apply(
        &self,
        tx: &mut Tx<'_>,
        id: &str,
        cmd: Command,
        access: &knowledge::Access,
        effects: &mut Effects,
    ) -> Result<MutationOutcome> {
        match cmd {
            Command::Knowledge(cmd) => knowledge::apply(tx, self, id, cmd, access, effects)
                .await
                .map(MutationOutcome::Knowledge),
            Command::UpdateProject {
                version,
                reason,
                patch,
            } => self
                .update_project(tx, id, version, reason, patch, &mut effects.requirements)
                .await
                .map(MutationOutcome::UpdateProject),
            Command::RestoreProject {
                version,
                reason,
                source,
                token,
                return_archived,
            } => self
                .restore_project(
                    tx,
                    id,
                    project::Restore {
                        version,
                        reason,
                        source,
                        token,
                        return_archived,
                    },
                    effects,
                )
                .await
                .map(MutationOutcome::RestoreProject),
            Command::Work(cmd) => work::apply(tx, &self.scope, cmd, access, effects)
                .await
                .map(MutationOutcome::Work),
        }
    }
}
// Only the placeholder count varies. All values are bound parameters.
fn params(n: usize) -> String {
    (2..=n + 1)
        .map(|i| format!("${i}"))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod foundation_tests;
