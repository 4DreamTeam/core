//! Trusted host API. Nothing here is deserialized from MCP arguments.
use crate::Result;
use crate::{
    Database, Engine,
    storage::{Storage, Tx},
};
use sqlx::AnyConnection;
use std::{future::Future, pin::Pin, sync::Arc};
use uuid::Uuid;

#[derive(Clone, Debug)]
/// Authenticated identity bound by the host. Never take either UUID from untrusted command fields.
pub struct ExecutionContext {
    pub(crate) project_id: String,
    pub(crate) actor_id: String,
}
impl ExecutionContext {
    /// Pair a verified project with the authenticated actor. Authorization still occurs on each call.
    pub fn new(project_id: Uuid, actor_id: Uuid) -> Self {
        Self {
            project_id: project_id.to_string(),
            actor_id: actor_id.to_string(),
        }
    }
    /// Canonical project UUID for scoped host queries.
    pub fn project_id(&self) -> &str {
        &self.project_id
    }
    /// Canonical actor UUID for permissions and receipt keys.
    pub fn actor_id(&self) -> &str {
        &self.actor_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
/// Project-level checks. Document grants apply in addition.
pub enum Permission {
    /// Read the project, required for scoped operations.
    Read,
    /// Modify tasks and existing Knowledge within grants.
    Write,
    /// Change Project settings, restore revisions or administer this project.
    ManageProject,
    /// Create a document without parents.
    CreateRoot,
    /// Create below writable parents.
    CreateChild,
    /// Apply a transfer plan with unrestricted Knowledge access.
    Import,
}

/// A permission decision. Return Ok(false) for denial and Err for a failed check.
pub type Decision<'a> = Pin<Box<dyn Future<Output = Result<bool>> + Send + 'a>>;

/// Direct Knowledge grants in this transaction. A failed lookup must abort the call.
pub type Grants<'a> = Pin<Box<dyn Future<Output = Result<crate::knowledge::Access>> + Send + 'a>>;
/// Project permissions and optional direct grants. Knowledge propagates grants down active edges.
/// Use only the supplied transaction connection. Core owns commit and rollback.
/// Propagate SQLx errors with `?`. For private policy failures, log locally and
/// return `Err(fourdt_core::Error::host())`. Never put private details in a code.
pub trait Policy: Send + Sync + 'static {
    /// Check presentation in the current read snapshot without acquiring writer locks.
    fn projection<'a>(
        &'a self,
        conn: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
        permission: Permission,
    ) -> Decision<'a> {
        self.allows(conn, scope, permission)
    }
    /// Validate an assignment in this transaction. By default only self-assignment is allowed.
    fn assignee<'a>(
        &'a self,
        _: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
        id: &'a str,
    ) -> Decision<'a> {
        Box::pin(async move { Ok(id == scope.actor_id()) })
    }
    /// Return direct grants for this scope. Core expands them along active links.
    fn knowledge<'a>(
        &'a self,
        conn: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
    ) -> Grants<'a>;
    /// Check the requested permission on the supplied connection. Fail closed on lookup errors.
    fn allows<'a>(
        &'a self,
        connection: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
        permission: Permission,
    ) -> Decision<'a>;
}
struct LocalOwner;
impl Policy for LocalOwner {
    fn knowledge<'a>(&'a self, _: &'a mut AnyConnection, _: &'a ExecutionContext) -> Grants<'a> {
        Box::pin(async { Ok(crate::knowledge::Access::All) })
    }

    fn allows<'a>(
        &'a self,
        _: &'a mut AnyConnection,
        _: &'a ExecutionContext,
        _: Permission,
    ) -> Decision<'a> {
        Box::pin(async { Ok(true) })
    }
}

/// Embedded host. Only trusted provisioning code should hold this handle.
/// Pass a scoped Engine to request handlers.
#[derive(Clone)]
pub struct Core {
    pub(crate) store: Storage,
    pub(crate) policy: Arc<dyn Policy>,
}
impl Core {
    /// Initialize dedicated embedded storage. Provision projects separately.
    pub async fn init(db: Database, policy: impl Policy) -> Result<Self> {
        Ok(Self {
            store: Storage::embedded(db, true).await?,
            policy: Arc::new(policy),
        })
    }
    /// Validate and reopen embedded storage with the current host policy.
    pub async fn open(db: Database, policy: impl Policy) -> Result<Self> {
        Ok(Self {
            store: Storage::embedded(db, false).await?,
            policy: Arc::new(policy),
        })
    }
    /// Create a project as a trusted administrator. Use provision_with to add membership atomically.
    pub async fn provision(&self, scope: &ExecutionContext, name: &str, brief: &str) -> Result<()> {
        self.provision_with(scope, name, brief, async |_| Ok(None), async |_| Ok(()))
            .await
    }
    /// Inspect one project in a consistent read snapshot. This trusted, administrative
    /// operation checks the complete domain, including private records. The host
    /// must authorize the operator and verify its own external journal separately.
    /// Available without default features. Fails on a missing project, storage
    /// error or inconsistent data. Never expose the counts to scoped readers.
    ///
    /// ```no_run
    /// # async fn check(core: &fourdt_core::Core, authorized: uuid::Uuid) -> fourdt_core::Result<()> {
    /// let report: fourdt_core::ProjectReport = core.verify_project(authorized).await?;
    /// assert_eq!(report.project_id, authorized);
    /// println!("{} tasks at project version {}", report.tasks, report.project_version);
    /// # Ok(()) }
    /// ```
    pub async fn verify_project(&self, project: Uuid) -> Result<crate::ProjectReport> {
        let mut tx = self.store.begin(false).await?;
        self.store.prepare(&mut tx, "embedded", false).await?;
        let report = crate::integrity::inspect(&mut tx, &project.to_string(), false).await?;
        tx.commit().await?;
        Ok(report)
    }

    /// Bind the verified identity. A handle alone confers no permission.
    pub fn scope(&self, scope: ExecutionContext) -> Engine {
        Engine {
            store: self.store.clone(),
            scope,
            policy: self.policy.clone(),
        }
    }
}

impl Engine {
    /// Initialize a dedicated installation as its unrestricted local owner.
    /// Never use this entry point for an untrusted host request.
    pub async fn init(db: Database, name: &str, brief: &str) -> Result<Self> {
        let (store, scope) = Storage::local(db, Some((name, brief))).await?;
        Ok(Self {
            store,
            scope,
            policy: Arc::new(LocalOwner),
        })
    }
    /// Reopen a Standalone installation with full local owner privileges.
    /// Embedded applications should use [Core::scope] and a [Policy].
    pub async fn open(db: Database) -> Result<Self> {
        let (store, scope) = Storage::local(db, None).await?;
        Ok(Self {
            store,
            scope,
            policy: Arc::new(LocalOwner),
        })
    }
    pub(crate) async fn begin(&self, permission: Permission) -> Result<Tx<'static>> {
        let write = permission != Permission::Read;
        let mut tx = self.store.begin(write).await?;
        if write {
            self.store.lock(&mut tx, self.scope.project_id()).await?;
        }
        ensure!(
            self.policy
                .allows(&mut tx, &self.scope, Permission::Read)
                .await?,
            "resource_unavailable"
        );
        if write {
            ensure!(
                self.policy.allows(&mut tx, &self.scope, permission).await?,
                "resource_unavailable"
            );
        } else {
            let exists = sqlx::query("SELECT project_id FROM projects WHERE project_id=$1")
                .bind(self.scope.project_id())
                .fetch_optional(&mut *tx)
                .await?;
            ensure!(exists.is_some(), "resource_unavailable");
        }
        Ok(tx)
    }
}
