//! Callbacks run only inside the trusted host. The host never owns commit.
//! Do not start a transaction, switch connections or perform network I/O in a callback.
use crate::MutationResult;
use crate::Result;
use crate::{
    Command, Core, Database, Engine, ExecutionContext, Permission, Policy, Storage,
    knowledge::{self, Access, Level},
    storage, valid_text, work,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{AnyConnection, query, query_as};
use std::{collections::BTreeMap, future::Future, sync::Arc};
use uuid::Uuid;

#[derive(Debug)]
/// Document identity for host grants and transactional effects.
pub struct Document {
    /// Project-local key.
    pub key: String,
    /// Persistent document UUID.
    pub record_id: Uuid,
}

#[derive(Debug)]
/// Link affected by a Knowledge command.
pub struct EdgeChange {
    /// Parent document key.
    pub parent: String,
    /// Child document key.
    pub child: String,
    /// True for a live link after the command.
    pub active: bool,
}

#[derive(Default, Debug)]
/// Changes visible to [Journal::effects] before commit. Queue external work transactionally.
pub struct Effects {
    /// Newly allocated documents.
    pub created: Vec<Document>,
    /// Documents removed from active use.
    pub archived: Vec<Document>,
    /// Documents returned from the archive.
    pub reactivated: Vec<Document>,
    /// Changes to direct parent links.
    pub edges: Vec<EdgeChange>,
    /// New task number and persistent UUID, absent for other operations.
    pub created_task: Option<(i64, Uuid)>,
    pub(crate) requirements: Requirements,
}
impl Effects {
    pub(crate) fn edge(&mut self, parent: &str, child: &str, active: bool) {
        self.edges.push(EdgeChange {
            parent: parent.into(),
            child: child.into(),
            active,
        });
    }
}

/// Saved alongside the response. Check the original targets even if a
/// conflicting retry names completely different objects.
#[derive(Default, Debug, Serialize, Deserialize)]
pub(crate) struct Requirements {
    documents: BTreeMap<String, Level>,
    unrestricted: bool,
    permissions: Vec<Permission>,
}
impl Requirements {
    pub(crate) fn need(&mut self, key: &str, level: Level) {
        self.documents
            .entry(key.into())
            .and_modify(|v| *v = level.max(*v))
            .or_insert(level);
    }
    pub(crate) fn unrestricted(&mut self) {
        self.unrestricted = true;
    }
    pub(crate) fn check(&self, access: &Access) -> Result<()> {
        if self.unrestricted {
            access.unrestricted()?;
        }
        for (key, level) in &self.documents {
            access.need(key, *level)?;
        }
        Ok(())
    }
}

/// Store this as a unit, scoped by project, actor and mutation ID.
#[derive(Serialize, Deserialize)]
pub struct Receipt {
    hash: String,
    requirements: Requirements,
    #[serde(deserialize_with = "crate::input::unique_value")]
    answer: Value,
}

/// A trusted host supplies one journal per operation. Core checks authorization
/// and identity before disclosing the answer. Effects only run on first execution.
/// Use only the supplied connection. Never begin, commit, roll back, switch
/// connections or call external services here. Return errors to abort the write.
/// Use `?` for SQLx and Core calls. Return [crate::Error::host] on private
/// failures. A failed lookup must never be reported as a missing receipt.
pub trait Journal: Sync {
    /// Return the complete receipt for this scope and ID. Return None only on a miss.
    fn replay(
        &self,
        conn: &mut AnyConnection,
    ) -> impl Future<Output = Result<Option<Receipt>>> + Send;
    /// Apply transactional host changes, including grants for created documents.
    fn effects(
        &self,
        conn: &mut AnyConnection,
        effects: &Effects,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Persist the entire receipt atomically with those effects.
    fn record(
        &self,
        conn: &mut AnyConnection,
        receipt: &Receipt,
    ) -> impl Future<Output = Result<()>> + Send;
}

impl Core {
    /// Create both schemas in one transaction or validate both on reopen.
    /// The host may install its schema only if fresh is true.
    pub async fn postgres(
        url: String,
        policy: impl Policy,
        install: bool,
        host: impl AsyncFnOnce(&mut AnyConnection, bool) -> Result<()>,
    ) -> Result<Self> {
        let store = Storage::connect(Database::Postgres(url), install).await?;
        let mut tx = store.begin(install).await?;
        let fresh = store.prepare(&mut tx, "embedded", install).await?;
        host(&mut tx, fresh).await?;
        tx.commit().await?;
        Ok(Self {
            store,
            policy: Arc::new(policy),
        })
    }

    /// Revalidate the embedded layout and the host in one read-only snapshot.
    pub async fn check_embedded(
        &self,
        host: impl AsyncFnOnce(&mut AnyConnection) -> Result<()>,
    ) -> Result<()> {
        let mut tx = self.store.begin(false).await?;
        self.store.prepare(&mut tx, "embedded", false).await?;
        host(&mut tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Before a project exists, serialize by actor/request in the host.
    pub async fn provision_with<T>(
        &self,
        scope: &ExecutionContext,
        name: &str,
        brief: &str,
        replay: impl AsyncFnOnce(&mut AnyConnection) -> Result<Option<T>>,
        complete: impl AsyncFnOnce(&mut AnyConnection) -> Result<T>,
    ) -> Result<T> {
        self.provision_localized_with(scope, name, brief, "en", replay, complete)
            .await
    }

    /// Record the requested language in the first revision, atomically with ownership.
    pub async fn provision_localized_with<T>(
        &self,
        scope: &ExecutionContext,
        name: &str,
        brief: &str,
        language: &str,
        replay: impl AsyncFnOnce(&mut AnyConnection) -> Result<Option<T>>,
        complete: impl AsyncFnOnce(&mut AnyConnection) -> Result<T>,
    ) -> Result<T> {
        let mut tx = self.store.begin(true).await?;
        let result = if let Some(saved) = replay(&mut tx).await? {
            saved
        } else {
            storage::provision(&mut tx, scope, name, brief, language).await?;
            complete(&mut tx).await?
        };
        tx.commit().await?;
        Ok(result)
    }

    /// Host-only administrative writes follow the same lock order as mutations.
    pub async fn administer<T>(
        &self,
        scope: &ExecutionContext,
        action: impl AsyncFnOnce(&mut AnyConnection) -> Result<T>,
    ) -> Result<T> {
        let mut tx = self
            .scope(scope.clone())
            .begin(Permission::ManageProject)
            .await?;
        let result = action(&mut tx).await?;
        tx.commit().await?;
        Ok(result)
    }

    /// Execute with a trusted host journal under the actor's current permissions.
    /// Available in all profiles. The host authenticates the scope and keys its
    /// [Journal] by project, actor and ID. Use one journal consistently for retries.
    /// Core commits only after effects, result conversion and recording succeed.
    /// A callback error aborts both sides. See [Engine::mutate] for conflicts,
    /// lost replies and the common return type.
    pub async fn mutate_with(
        &self,
        scope: &ExecutionContext,
        id: &str,
        command: Command,
        journal: &impl Journal,
    ) -> Result<MutationResult> {
        self.scope(scope.clone())
            .run(id, command, journal, true)
            .await
    }
}

struct Receipts<'a> {
    scope: &'a ExecutionContext,
    id: &'a str,
}
impl Journal for Receipts<'_> {
    async fn replay(&self, conn: &mut AnyConnection) -> Result<Option<Receipt>> {
        let previous:Option<(String,String,String)>=query_as(
            "SELECT request_hash,requirements,result FROM receipts WHERE project_id=$1 AND actor_id=$2 AND mutation_id=$3")
            .bind(self.scope.project_id()).bind(self.scope.actor_id()).bind(self.id).fetch_optional(conn).await?;
        let Some((hash, checks, answer)) = previous else {
            return Ok(None);
        };
        Ok(Some(Receipt {
            hash,
            requirements: serde_json::from_str(&checks)?,
            answer: crate::input::json(answer.as_bytes())
                .map_err(|_| crate::Error::from_code("invalid_receipt_result"))?,
        }))
    }
    async fn effects(&self, _: &mut AnyConnection, _: &Effects) -> Result<()> {
        Ok(())
    }
    async fn record(&self, conn: &mut AnyConnection, receipt: &Receipt) -> Result<()> {
        query(
            "INSERT INTO receipts(project_id,actor_id,mutation_id,request_hash,requirements,result)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(self.scope.project_id())
        .bind(self.scope.actor_id())
        .bind(self.id)
        .bind(&receipt.hash)
        .bind(serde_json::to_string(&receipt.requirements)?)
        .bind(receipt.answer.to_string())
        .execute(conn)
        .await?;
        Ok(())
    }
}

impl Command {
    fn permission(&self) -> Permission {
        match self {
            Self::UpdateProject { .. } | Self::RestoreProject { .. } => Permission::ManageProject,
            Self::Knowledge(knowledge::Mutation::Create { parents, .. }) if parents.is_empty() => {
                Permission::CreateRoot
            }
            Self::Knowledge(knowledge::Mutation::Create { .. }) => Permission::CreateChild,
            Self::Knowledge(knowledge::Mutation::Import(_)) => Permission::Import,
            _ => Permission::Write,
        }
    }
}

impl Engine {
    /// Write using Core's own receipts in any profile. For host effects use
    /// [Core::mutate_with]. Requires project read and command-specific permissions.
    /// Current rights on original targets are checked even for retries.
    ///
    /// Retry an unknown outcome with identical arguments and ID. A different
    /// command under that ID yields `idempotency_conflict`. For `version_conflict`
    /// read current state and use a new ID for the revised command.
    ///
    /// ```no_run
    /// # async fn example(engine: &fourdt_core::Engine) -> fourdt_core::Result<()> {
    /// use fourdt_core::{Command, MutationOutcome, ProjectPatch};
    /// let project = engine.project().await?;
    /// let same = || Command::UpdateProject {
    ///     version: project.version, reason: "Check".into(),
    ///     patch: ProjectPatch { brief: Some(project.brief.clone()), ..Default::default() },
    /// };
    /// let first = engine.mutate("check-brief", same()).await?;
    /// assert!(!first.replayed);
    /// let MutationOutcome::UpdateProject(change) = &first.outcome else { unreachable!() };
    /// assert!(!change.changed && change.changed_fields.is_empty());
    /// let retry = engine.mutate("check-brief", same()).await?;
    /// assert!(retry.replayed);
    /// assert_eq!(first.outcome, retry.outcome);
    /// # Ok(()) }
    /// ```
    pub async fn mutate(&self, id: &str, command: Command) -> Result<MutationResult> {
        let receipts = Receipts {
            scope: &self.scope,
            id,
        };
        self.run(id, command, &receipts, false).await
    }

    pub(crate) async fn require_permission(
        &self,
        tx: &mut crate::Tx<'_>,
        checks: &mut Requirements,
        permission: Permission,
        preview: bool,
    ) -> Result<()> {
        let allowed = if preview {
            self.policy.projection(tx, &self.scope, permission).await?
        } else {
            self.policy.allows(tx, &self.scope, permission).await?
        };
        ensure!(allowed, "resource_unavailable");
        checks.permissions.push(permission);
        Ok(())
    }

    async fn run(
        &self,
        id: &str,
        command: Command,
        journal: &impl Journal,
        hosted: bool,
    ) -> Result<MutationResult> {
        ensure!(valid_text(id, 128), "invalid_mutation_id");
        ensure!(
            !matches!(
                &command,
                Command::Knowledge(knowledge::Mutation::Archive {
                    confirm: Some(false),
                    ..
                })
            ),
            "archive_declined"
        );
        let hash = crate::checksum::digest(&(
            self.scope.project_id(),
            self.scope.actor_id(),
            id,
            &command,
        ))?;
        let permission = command.permission();
        let mut tx = self.begin(permission).await?;
        let access = self.visibility(&mut tx).await?;
        let mut effects = Effects::default();
        let checks = &mut effects.requirements;
        checks.permissions.push(permission);
        match &command {
            Command::Knowledge(cmd) => cmd.requirements(checks),
            Command::Work(cmd) => cmd.requirements(checks),
            Command::UpdateProject { .. } | Command::RestoreProject { .. } => (),
        }
        let creating = matches!(permission, Permission::CreateRoot | Permission::CreateChild);
        // A restricted writer must have a host capable of granting access.
        if creating && !hosted {
            checks.unrestricted();
        }
        checks.check(&access)?;
        if let Some(receipt) = journal.replay(&mut tx).await? {
            receipt.requirements.check(&access)?;
            for required in receipt.requirements.permissions {
                if required != permission {
                    ensure!(
                        self.policy.allows(&mut tx, &self.scope, required).await?,
                        "resource_unavailable"
                    );
                }
            }
            ensure!(receipt.hash == hash, "idempotency_conflict");
            let saved = MutationResult::replay(&command, receipt.answer)
                .map_err(|_| crate::Error::from_code("invalid_receipt_result"))?;
            tx.commit().await?;
            return Ok(saved);
        }
        let assignee = match &command {
            Command::Work(work::Mutation::Create(c)) => c.assignee_user_id.as_deref(),
            Command::Work(work::Mutation::Plan {
                action: work::Plan::Update { patch },
                ..
            }) => patch.assignee_user_id.as_ref().and_then(|a| a.as_deref()),
            _ => None,
        };
        if let Some(id) = assignee {
            ensure!(
                self.policy.assignee(&mut tx, &self.scope, id).await?,
                "resource_unavailable"
            );
        }
        let output = self
            .apply(&mut tx, id, command, &access, &mut effects)
            .await?;
        journal.effects(&mut tx, &effects).await?;
        if !effects.created.is_empty() {
            let current = self.visibility(&mut tx).await?;
            for document in &effects.created {
                current.need(&document.key, Level::Manage)?;
                effects.requirements.need(&document.key, Level::Read);
            }
        }
        let result = MutationResult {
            replayed: false,
            outcome: output,
        };
        let answer = serde_json::to_value(&result)?;
        let receipt = Receipt {
            hash,
            requirements: effects.requirements,
            answer,
        };
        journal.record(&mut tx, &receipt).await?;
        tx.commit().await?;
        Ok(result)
    }
}

impl Core {
    /// Trusted host services (identity, invitations, installation). Core owns
    /// commit. The callback must acquire project locks before membership locks.
    pub async fn host_transaction<T>(
        &self,
        write: bool,
        action: impl AsyncFnOnce(&mut AnyConnection) -> Result<T>,
    ) -> Result<T> {
        let mut tx = self.store.begin(write).await?;
        // Drop schedules a rollback on the pooled connection. A retry on
        // another connection using SKIP LOCKED must see the released row now.
        match action(&mut tx).await {
            Ok(value) => {
                tx.commit().await?;
                Ok(value)
            }
            Err(error) => {
                tx.rollback().await?;
                Err(error)
            }
        }
    }

    /// The access snapshot and the host effect share the authorization lock.
    pub async fn document_action<T>(
        &self,
        scope: &ExecutionContext,
        key: &str,
        action: impl AsyncFnOnce(&mut AnyConnection) -> Result<T>,
    ) -> Result<T> {
        let engine = self.scope(scope.clone());
        let mut tx = engine.begin(Permission::Write).await?;
        engine.visibility(&mut tx).await?.need(key, Level::Manage)?;
        let result = action(&mut tx).await?;
        tx.commit().await?;
        Ok(result)
    }
}
