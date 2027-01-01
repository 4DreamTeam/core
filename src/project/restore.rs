use super::*;

pub(crate) struct Restore {
    pub version: i64,
    pub reason: String,
    pub source: i64,
    pub token: String,
    pub return_archived: bool,
}

/// Reviewed Project changes and document effects. No changes have been applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePlan {
    /// Current Project version required for execution.
    pub expected_version: i64,
    /// Source snapshot. Its version identifies the revision to restore.
    pub target: Project,
    /// Differences from the current Project, empty for a no-op.
    pub changed_fields: Vec<Field>,
    /// Target pins with historical and current versions.
    pub knowledge: Vec<KnowledgeBinding>,
    /// Current pins that would be dropped, in their present order.
    pub removed_pins: Vec<KnowledgeBinding>,
    /// Target keys requiring explicit consent to return from the archive.
    pub archived: Vec<String>,
    /// Opaque approval token for this actor and plan. Pass unchanged.
    pub token: String,
}

impl Engine {
    async fn restore_plan(
        &self,
        tx: &mut Tx<'_>,
        old: &Project,
        source: i64,
        checks: &mut Requirements,
        preview: bool,
    ) -> Result<RestorePlan> {
        let p = self.scope.project_id();
        let target = load(tx, p, Some(source)).await?;
        old.require_links(checks);
        target.require_links(checks);
        let access = self.visibility(tx).await?;
        checks.check(&access)?;
        let knowledge = history::compare(tx, p, &target).await?;
        // Removing a pin is also part of the approved plan. A change to
        // that document requires another preview even if Project is unchanged.
        let mut removed = old.clone();
        removed
            .important_knowledge
            .retain(|link| !target.important_knowledge.iter().any(|r| r.key == link.key));
        let removed_pins = history::compare(tx, p, &removed).await?;
        let mut archived = vec![];
        for (link, doc) in target.important_knowledge.iter().zip(&knowledge) {
            if doc.archived {
                checks.need(&link.key, Level::Manage);
                archived.push(link.key.clone());
            }
        }
        if !archived.is_empty() {
            checks.check(&access)?;
            self.require_permission(tx, checks, Permission::Write, preview)
                .await?;
        }
        let changed_fields = target.changed_fields(old);
        let token = crate::checksum::digest(&(
            "project_restore",
            p,
            self.scope.actor_id(),
            old,
            &target,
            &knowledge,
            &removed_pins,
        ))?;
        Ok(RestorePlan {
            expected_version: old.version,
            target,
            changed_fields,
            knowledge,
            removed_pins,
            archived,
            token,
        })
    }

    /// Preview restoring source at the expected Project version without writing.
    /// Requires Read, ManageProject and access to all current and target pins.
    /// Reactivation also requires Write and Manage on the archived documents.
    /// A version conflict requires a fresh read. After reviewing the plan, use
    /// [crate::Command::RestoreProject]. A stale token requires a fresh preview.
    pub async fn project_restore_preview(&self, expected: i64, source: i64) -> Result<RestorePlan> {
        let mut tx = self.begin(Permission::Read).await?;
        self.check_history(&mut tx).await?;
        let old = current(&mut tx, self.scope.project_id(), expected).await?;
        let plan = self
            .restore_plan(&mut tx, &old, source, &mut Requirements::default(), true)
            .await?;
        tx.commit().await?;
        Ok(plan)
    }

    pub(crate) async fn restore_project(
        &self,
        tx: &mut Tx<'_>,
        id: &str,
        request: Restore,
        effects: &mut Effects,
    ) -> Result<crate::ProjectChange> {
        validate_reason(&request.reason)?;
        let old = current(tx, self.scope.project_id(), request.version).await?;
        let plan = self
            .restore_plan(tx, &old, request.source, &mut effects.requirements, false)
            .await?;
        ensure!(plan.token == request.token, "stale_plan");
        ensure!(
            plan.archived.is_empty() || request.return_archived,
            "archive_confirmation_required"
        );
        for (link, doc) in plan.target.important_knowledge.iter().zip(&plan.knowledge) {
            if doc.archived {
                knowledge::reactivate(tx, &self.scope, &link.key, doc.current_version, effects)
                    .await?;
            }
        }
        save(
            tx,
            &self.scope,
            &old,
            plan.target,
            NewRevision {
                origin: "restore",
                reason: &request.reason,
                mutation: Some(id),
                restored_from: Some(request.source),
            },
        )
        .await
    }
}
