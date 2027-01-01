use super::*;

/// Compare one pin at the time of a Project revision with its document now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeBinding {
    /// Key in this project.
    pub key: String,
    /// Zero-based pin slot at the Project revision.
    pub position: u8,
    /// Stable Knowledge record UUID.
    pub record_id: String,
    /// Document revision bound when Project was saved.
    pub version: i64,
    /// Revision supplying the bound text. Pass to [Engine::knowledge_revision].
    pub text_version: i64,
    /// Latest document version at read time, including lifecycle changes.
    pub current_version: i64,
    /// Whether the document is currently archived.
    pub archived: bool,
}

pub(super) async fn compare(
    tx: &mut Tx<'_>,
    p: &str,
    state: &Project,
) -> Result<Vec<KnowledgeBinding>> {
    let raw: String =
        query_scalar("SELECT bindings FROM project_revisions WHERE project_id=$1 AND version=$2")
            .bind(p)
            .bind(state.version)
            .fetch_one(&mut **tx)
            .await?;
    let bindings: Bindings = serde_json::from_str(&raw)?;
    let mut result = vec![];
    for link in &state.important_knowledge {
        let binding = bindings
            .get(&link.key)
            .ok_or_else(|| crate::Error::from_code("resource_unavailable"))?;
        let (text_version,current_version,archived):(i64,i64,i64)=query_as(
          "SELECT r.text_version,k.version,k.archived FROM knowledge k JOIN knowledge_revisions r USING(project_id,doc_key)
           WHERE k.project_id=$1 AND k.doc_key=$2 AND k.record_id=$3 AND r.version=$4 AND r.kind<>'archived'")
          .bind(p).bind(&link.key).bind(&binding.record_id).bind(binding.version).fetch_one(&mut **tx).await?;
        result.push(KnowledgeBinding {
            key: link.key.clone(),
            position: link.position,
            record_id: binding.record_id.clone(),
            version: binding.version,
            text_version,
            current_version,
            archived: archived == 1,
        });
    }
    Ok(result)
}

/// How a Project revision was created. Only restoration carries a source version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Initial state (v1), without a mutation ID.
    Init,
    /// Explicit Project edit with its client mutation ID.
    Update(String),
    /// Automatic unpinning by a Knowledge archive command with this ID.
    Archive(String),
    /// Restore command referencing an earlier Project revision.
    Restore {
        /// ID supplied by the restoring client.
        client_mutation_id: String,
        /// Source Project version, not the resulting version.
        restored_from: i64,
    },
}

// The wire contract always includes both nullable fields.
impl Serialize for Origin {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields<'a> {
            origin: &'a str,
            client_mutation_id: Option<&'a str>,
            restored_from: Option<i64>,
        }
        let (origin, client_mutation_id, restored_from) = match self {
            Self::Init => ("init", None, None),
            Self::Update(id) => ("update", Some(id.as_str()), None),
            Self::Archive(id) => ("archive", Some(id.as_str()), None),
            Self::Restore {
                client_mutation_id,
                restored_from,
            } => (
                "restore",
                Some(client_mutation_id.as_str()),
                Some(*restored_from),
            ),
        };
        Fields {
            origin,
            client_mutation_id,
            restored_from,
        }
        .serialize(serializer)
    }
}

/// Audit information common to history pages and individual revisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionMetadata {
    /// Project version assigned to this revision.
    pub version: i64,
    /// UUID of the actor who made the change.
    pub actor_id: String,
    /// Unix time in milliseconds. Use version for ordering.
    pub changed_at_ms: i64,
    /// Operation and applicable command identifiers.
    #[serde(flatten)]
    pub origin: Origin,
    /// Recorded explanation. Empty when none was supplied.
    pub reason: String,
    /// Changed Project fields in canonical order. All fields for v1.
    pub changed_fields: Vec<Field>,
}

/// A single Project version with the pins visible to this reader today.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Revision {
    /// Audit information for the requested version.
    pub revision: RevisionMetadata,
    /// Historical state with inaccessible pins omitted.
    pub project: Project,
    /// Historical and current document versions in visible pin order.
    pub knowledge: Vec<KnowledgeBinding>,
}

/// One page of Project history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    /// Up to 20 entries, newest first.
    pub items: Vec<RevisionMetadata>,
    /// Exclusive upper bound to pass to the next call. None ends traversal.
    pub next_before: Option<i64>,
}

fn metadata(row: sqlx::any::AnyRow) -> Result<RevisionMetadata> {
    use sqlx::Row;
    let version: i64 = row.try_get("version")?;
    let id: Option<String> = row.try_get("mutation_id")?;
    let source: Option<i64> = row.try_get("restored_from")?;
    let origin = match (row.try_get("origin")?, id, source) {
        ("init", None, None) if version == 1 => Origin::Init,
        ("update", Some(id), None) => Origin::Update(id),
        ("archive", Some(id), None) => Origin::Archive(id),
        ("restore", Some(client_mutation_id), Some(restored_from))
            if (1..version).contains(&restored_from) =>
        {
            Origin::Restore {
                client_mutation_id,
                restored_from,
            }
        }
        _ => bail!("invalid_project_origin"),
    };
    let changed_fields = read_fields(row.try_get("changed_fields")?, version == 1)?;
    ensure!(!changed_fields.is_empty(), "invalid_project_change");
    Ok(RevisionMetadata {
        version,
        actor_id: row.try_get("actor_id")?,
        changed_at_ms: row.try_get("changed_at_ms")?,
        origin,
        reason: row.try_get("reason")?,
        changed_fields,
    })
}
impl Engine {
    pub(super) async fn check_history(&self, tx: &mut Tx<'_>) -> Result<()> {
        ensure!(
            self.policy
                .projection(tx, &self.scope, Permission::ManageProject)
                .await?,
            "resource_unavailable"
        );
        Ok(())
    }

    /// Read a Project version and compare pins under current Knowledge grants.
    /// Requires Read and ManageProject. Missing revisions and denied access fail.
    pub async fn project_revision(&self, version: i64) -> Result<Revision> {
        let mut tx = self.begin(Permission::Read).await?;
        self.check_history(&mut tx).await?;
        let p = self.scope.project_id();
        let access = self.visibility(&mut tx).await?;
        let mut project = load(&mut tx, p, Some(version)).await?;
        project
            .important_knowledge
            .retain(|r| access.can(&r.key, Level::Read));
        let links = compare(&mut tx, p, &project).await?;
        let row=query("SELECT version,actor_id,changed_at_ms,origin,reason,mutation_id,restored_from,changed_fields
            FROM project_revisions WHERE project_id=$1 AND version=$2")
            .bind(p).bind(version).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Revision {
            revision: metadata(row)?,
            project,
            knowledge: links,
        })
    }

    /// List up to 20 revisions, newest first. Requires Read and ManageProject.
    /// Start with None. Pass [History::next_before] only while it is Some.
    /// An exclusive bound of 1 yields an empty page.
    pub async fn project_history(&self, before: Option<i64>) -> Result<History> {
        let mut tx = self.begin(Permission::Read).await?;
        self.check_history(&mut tx).await?;
        let rows=query("SELECT version,actor_id,changed_at_ms,origin,reason,mutation_id,restored_from,changed_fields
            FROM project_revisions WHERE project_id=$1 AND version<$2 ORDER BY version DESC LIMIT 21")
            .bind(self.scope.project_id()).bind(before.unwrap_or(i64::MAX)).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        let more = rows.len() > 20;
        let items = rows
            .into_iter()
            .take(20)
            .map(metadata)
            .collect::<Result<Vec<_>>>()?;
        let next_before = more.then(|| items[19].version);
        Ok(History { items, next_before })
    }
}
