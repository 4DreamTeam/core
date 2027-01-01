//! Project context and host extensions share a single authorized snapshot.
use super::*;
use crate::work;

/// A visible pin enriched with the live document title and version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PinnedDocument {
    /// Document key in this project.
    pub key: String,
    /// Zero-based pin slot (0–4). Hidden pins can leave gaps.
    pub position: u8,
    /// Current document title.
    pub title: String,
    /// Current document version, independent of Project history.
    pub version: i64,
}

/// A visible, active document in the recent list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecentDocument {
    /// Document key in this project.
    pub key: String,
    /// Current document title.
    pub title: String,
    /// Current document version.
    pub version: i64,
}

/// Project context for the current actor. Use [Engine::project] for editable state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    /// Scoped Project UUID.
    pub project_id: String,
    /// Scoped actor UUID.
    pub actor_id: String,
    /// Shared Project version, starting at 1.
    pub version: i64,
    /// Display name.
    pub name: String,
    /// Project description, possibly empty.
    pub brief: String,
    /// Project language tag.
    pub language: String,
    /// Instructions for agents, possibly empty.
    pub user_instructions: String,
    /// Visible live documents in pin order.
    pub important_knowledge: Vec<PinnedDocument>,
    /// Default review requirement for new tasks.
    pub require_review_by_default: bool,
}

/// A single authorized snapshot for resuming work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    /// Project context and caller identity.
    pub project: ProjectSummary,
    /// Up to ten unarchived tasks ordered by attention, priority and activity.
    pub work: Vec<work::TaskPreview>,
    /// Counts across all unarchived tasks, independent of the preview limit.
    pub work_summary: work::WorkSummary,
    /// Up to ten visible active documents, most recently updated first.
    /// Pinned documents can also appear here.
    pub knowledge: Vec<RecentDocument>,
}

impl Engine {
    /// Read visible Project state and host data with Read permission.
    ///
    /// Trusted hosts receive the scoped identity and effective Knowledge grants.
    /// Use only the supplied connection for reads. Enforce grants on extra data.
    /// Do not start a transaction, switch connections, commit or use the network.
    /// Core commits on success and rolls back on error, propagating callback errors.
    pub async fn project_read_with<T>(
        &self,
        read: impl AsyncFnOnce(
            &mut sqlx::AnyConnection,
            &ExecutionContext,
            Project,
            Access,
        ) -> Result<T>,
    ) -> Result<T> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let project = self.visible_project(&mut tx, &access).await?;
        let value = read(&mut tx, &self.scope, project, access).await?;
        tx.commit().await?;
        Ok(value)
    }

    /// Read current context, recent Knowledge and Work in one snapshot.
    /// Requires Read. Current Knowledge grants filter both document lists.
    ///
    /// ```
    /// # async fn show(engine: &fourdt_core::Engine) -> fourdt_core::Result<()> {
    /// let context = engine.resume().await?;
    /// println!("{} has {} open reviews", context.project.name, context.work_summary.review);
    /// for pin in context.project.important_knowledge {
    ///     println!("{} v{}", pin.title, pin.version);
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn resume(&self) -> Result<Resume> {
        self.resume_with(async |_, v| Ok(v)).await
    }

    /// Extend [Self::resume] in the same authorized read snapshot.
    ///
    /// Trusted hosts may return their own type. Use only the supplied connection
    /// for reads. Do not start a transaction, switch connections, commit or use
    /// the network. Core commits on success and rolls back on error, propagating
    /// callback errors. Enforce host access rules on any additional data.
    pub async fn resume_with<T>(
        &self,
        decorate: impl AsyncFnOnce(&mut sqlx::AnyConnection, Resume) -> Result<T>,
    ) -> Result<T> {
        let p = self.scope.project_id();
        let mut tx = self.begin(Permission::Read).await?;
        let (work, work_summary) = work::resume(&mut tx, p).await?;
        let access = self.visibility(&mut tx).await?;
        let sql = if matches!(access, Access::All) {
            "SELECT doc_key,title,version FROM knowledge WHERE project_id=$1 AND archived=0 ORDER BY updated_us DESC,doc_key LIMIT 10"
        } else {
            "SELECT doc_key,title,version FROM knowledge WHERE project_id=$1 AND archived=0 ORDER BY updated_us DESC,doc_key"
        };
        let docs: Vec<(String, String, i64)> = query_as(sql).bind(p).fetch_all(&mut *tx).await?;
        let knowledge = docs
            .into_iter()
            .filter(|(key, ..)| access.can(key, Level::Read))
            .take(10)
            .map(|(key, title, version)| RecentDocument {
                key,
                title,
                version,
            })
            .collect();
        let project = self.project_summary(&mut tx, &access).await?;
        let result = decorate(
            &mut tx,
            Resume {
                project,
                work,
                work_summary,
                knowledge,
            },
        )
        .await?;
        tx.commit().await?;
        Ok(result)
    }

    async fn project_summary(&self, tx: &mut Tx<'_>, access: &Access) -> Result<ProjectSummary> {
        let state = self.visible_project(tx, access).await?;
        let mut important_knowledge = Vec::with_capacity(state.important_knowledge.len());
        for link in state.important_knowledge {
            let (title,version)=query_as("SELECT title,version FROM knowledge WHERE project_id=$1 AND doc_key=$2 AND archived=0")
                .bind(self.scope.project_id()).bind(&link.key).fetch_one(&mut **tx).await?;
            important_knowledge.push(PinnedDocument {
                key: link.key,
                position: link.position,
                title,
                version,
            });
        }
        Ok(ProjectSummary {
            project_id: self.scope.project_id().into(),
            actor_id: self.scope.actor_id().into(),
            version: state.version,
            name: state.name,
            brief: state.brief,
            language: state.language,
            user_instructions: state.user_instructions,
            important_knowledge,
            require_review_by_default: state.require_review_by_default,
        })
    }
}
