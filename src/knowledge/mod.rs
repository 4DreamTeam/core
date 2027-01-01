//! Transactional Knowledge operations shared by MCP and the file-transfer host.
mod graph;
mod read;
mod result;
use crate::{
    checksum::digest,
    search::{self, Field, normalized},
    time::micros,
};
pub use result::*;
pub mod transfer;
use crate::Result;
pub use crate::markdown::Section;
use crate::{
    Document, Effects, Engine, ExecutionContext, Permission, Tx, check_batch, markdown, params,
    valid_key,
};
use graph::Graph;
pub(crate) use graph::confirmed;
pub use graph::{Access, ArchivePlan, Level};
pub use read::text_page;
pub use read::{Body, List, Mode, Read, ReadRequest, View};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use sqlx::{query, query_as, query_scalar};
use std::collections::{BTreeMap, BTreeSet};

/// Document content. Only paged history adapters substitute [TextPage] for String.
#[derive(Default, Clone, JsonSchema, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Record<B = String> {
    #[cfg_attr(
        doc,
        doc = "Lowercase ASCII letters or digits separated by single hyphens, at most 80 bytes."
    )]
    pub key: String,
    #[cfg_attr(doc, doc = "Document display title.")]
    pub title: String,
    #[cfg_attr(doc, doc = "Optional short description.")]
    pub summary: Option<String>,
    #[cfg_attr(doc, doc = "Markdown text, or a page for paged revision responses.")]
    pub body: B,
    #[cfg_attr(doc, doc = "Document labels in source order.")]
    pub tags: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "One exact text edit in a body patch.")]
pub enum Operation {
    #[cfg_attr(
        doc,
        doc = "Replace exactly one occurrence. Missing or ambiguous text rejects the patch."
    )]
    Replace {
        #[cfg_attr(doc, doc = "Nonempty literal to locate.")]
        old: String,
        #[cfg_attr(doc, doc = "Replacement text, empty for deletion.")]
        new: String,
    },
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Apply edits in order to one revision or fail the whole command."
)]
pub struct BodyPatch {
    #[cfg_attr(doc, doc = "One to twenty replacements.")]
    pub operations: Vec<Operation>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("not"=json!({"required":["body","bodyPatch"]})))]
#[cfg_attr(
    doc,
    doc = "Partial document edit. None keeps a field. An unchanged normalized record yields empty_change."
)]
pub struct Patch {
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Replacement title.")]
    pub title: Option<String>,
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(doc, doc = "Some(None) clears the summary. Some(Some(text)) sets it.")]
    pub summary: Option<Option<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    #[cfg_attr(doc, doc = "Replace all tags. An empty list removes them.")]
    pub tags: Option<Vec<String>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(
        doc,
        doc = "Replace the entire Markdown body. Mutually exclusive with body_patch."
    )]
    pub body: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "BodyPatch")]
    #[cfg_attr(doc, doc = "Edit selected literals instead of replacing the body.")]
    pub body_patch: Option<BodyPatch>,
}
fn nullable<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(d).map(Some)
}
impl Record {
    pub(crate) fn search_fields(&self) -> [Field<'_>; 5] {
        [
            Field::new("body", self.body.as_str(), 1),
            Field::new("summary", self.summary.as_deref().unwrap_or_default(), 3),
            Field::new("tags", self.tags.join(" "), 5),
            Field::new("title", self.title.as_str(), 6),
            Field::new("key", self.key.as_str(), 8),
        ]
    }

    pub(crate) fn normalize(&mut self) -> Result<()> {
        ensure!(valid_key(&self.key), "invalid_key");
        self.title = self.title.trim().to_string();
        ensure!(
            !self.title.is_empty()
                && self.title.chars().count() <= 160
                && !self.title.contains(['\n', '\r', '\0']),
            "invalid_title"
        );
        self.summary = self
            .summary
            .take()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        ensure!(
            self.summary
                .as_ref()
                .is_none_or(|s| s.chars().count() <= 1000 && !s.contains('\0')),
            "invalid_summary"
        );
        ensure!(
            self.body.len() <= 262144 && !self.body.contains('\0'),
            "invalid_body"
        );
        let mut unique = BTreeSet::new();
        for tag in &mut self.tags {
            *tag = normalized(tag);
            ensure!(
                !tag.is_empty() && tag.chars().count() <= 64 && !tag.contains(['\0', '\n', '\r']),
                "invalid_tag"
            );
        }
        self.tags.retain(|t| unique.insert(t.clone()));
        ensure!(self.tags.len() <= 50, "too_many_tags");
        Ok(())
    }
    fn patch(&mut self, patch: Patch) -> Result<()> {
        ensure!(
            patch.body.is_none() || patch.body_patch.is_none(),
            "body_and_patch"
        );
        let original = self.clone();
        if let Some(v) = patch.title {
            self.title = v
        }
        if let Some(v) = patch.summary {
            self.summary = v
        }
        if let Some(v) = patch.tags {
            self.tags = v
        }
        if let Some(v) = patch.body {
            self.body = v
        }
        if let Some(patch) = patch.body_patch {
            ensure!(
                (1..=20).contains(&patch.operations.len())
                    && serde_json::to_vec(&patch)?.len() <= 262144,
                "invalid_patch"
            );
            for Operation::Replace { old, new } in patch.operations {
                ensure!(
                    !old.is_empty() && old.chars().count() <= 65536 && new.chars().count() <= 65536,
                    "invalid_patch"
                );
                let first = self
                    .body
                    .find(&old)
                    .ok_or_else(|| crate::Error::from_code("patch_not_found"))?;
                ensure!(self.body.rfind(&old) == Some(first), "patch_ambiguous");
                self.body.replace_range(first..first + old.len(), &new);
                ensure!(self.body.len() <= 262144, "invalid_body");
            }
        }
        self.normalize()?;
        ensure!(original != *self, "empty_change");
        Ok(())
    }
}

#[derive(Serialize)]
/// One Knowledge write. Core checks project permissions and grants again on retries.
pub enum Mutation {
    /// Create at version one with CreateRoot or CreateChild.
    Create {
        /// Initial content under a fresh key.
        record: Record,
        /// Writable parent keys, empty for a root.
        parents: Vec<String>,
    },
    /// Edit a writable active document.
    Update {
        /// Target document key.
        key: String,
        /// Expected document state version.
        version: i64,
        /// Only changed fields, with at most one body operation mode.
        patch: Patch,
        /// History note, at most 1000 characters.
        reason: String,
    },
    /// Change a directed parent link under management grants.
    Link {
        /// Target document key.
        key: String,
        /// Parent key.
        parent: String,
        /// True adds the link, false removes it.
        add: bool,
        /// Expected edge version, zero for a new pair.
        version: i64,
    },
    /// Copy a historical text revision into a new document version.
    RestoreRevision {
        /// Target document key.
        key: String,
        /// Expected document state version.
        version: i64,
        /// Earlier text version to copy.
        source: i64,
        /// History note, at most 1000 characters.
        reason: String,
    },
    /// Apply an authorized archive preview.
    Archive {
        /// Target document key.
        key: String,
        /// Expected document state version.
        version: i64,
        /// Unmodified archive plan token.
        token: String,
        /// Explicit true required for cascades. False always declines.
        confirm: Option<bool>,
    },
    /// Reactivate an archived document without restoring Project pins.
    Restore {
        /// Target document key.
        key: String,
        /// Expected document state version.
        version: i64,
    },
    /// Apply a reviewed transfer plan with Import permission.
    Import(Box<transfer::Import>),
}

impl Mutation {
    pub(crate) fn requirements(&self, access: &mut crate::Requirements) {
        match self {
            Self::Create { parents, .. } => {
                for key in parents {
                    access.need(key, Level::Write);
                }
            }
            Self::Import(_) => access.unrestricted(),
            Self::Update { key, .. } | Self::RestoreRevision { key, .. } => {
                access.need(key, Level::Write)
            }
            Self::Link { key, parent, .. } => {
                access.need(key, Level::Manage);
                access.need(parent, Level::Manage)
            }
            Self::Archive { key, .. } | Self::Restore { key, .. } => {
                access.need(key, Level::Manage)
            }
        }
    }
}

pub(crate) async fn require_active(tx: &mut Tx<'_>, p: &str, key: &str) -> Result<i64> {
    query_scalar("SELECT version FROM knowledge WHERE project_id=$1 AND doc_key=$2 AND archived=0")
        .bind(p)
        .bind(key)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| crate::Error::from_code("resource_unavailable"))
}
pub(crate) async fn load(tx: &mut Tx<'_>, p: &str, key: &str) -> Result<(Record, i64, bool)> {
    let row: Option<(String, i64, i64)> = query_as(
        "SELECT r.snapshot,k.version,k.archived FROM knowledge k JOIN knowledge_revisions r
         ON k.project_id=r.project_id AND k.doc_key=r.doc_key AND k.version=r.version
         WHERE k.project_id=$1 AND k.doc_key=$2",
    )
    .bind(p)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;
    let (raw, v, a) = row.ok_or_else(|| crate::Error::from_code("resource_unavailable"))?;
    Ok((serde_json::from_str(&raw)?, v, a == 1))
}
async fn revision(tx: &mut Tx<'_>, p: &str, key: &str, version: i64) -> Result<Record> {
    let raw: String = query_scalar(
        "SELECT snapshot FROM knowledge_revisions WHERE project_id=$1 AND doc_key=$2 AND version=$3 AND revision_id IS NOT NULL"
    )
        .bind(p).bind(key).bind(version).fetch_optional(&mut **tx).await?.ok_or_else(||crate::Error::from_code("resource_unavailable"))?;
    let record: Record = serde_json::from_str(&raw)?;
    ensure!(record.key == key, "invalid_knowledge_revision");
    Ok(record)
}

async fn event(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    key: &str,
    action: &str,
    reason: &str,
    details: Value,
) -> Result<(String, i64)> {
    let id = uuid::Uuid::new_v4().to_string();
    let us = micros()?;
    let at = us / 1000;
    let p = scope.project_id();
    let seq: i64 = query_scalar(
        "UPDATE projects SET generation=generation+1 WHERE project_id=$1 RETURNING generation",
    )
    .bind(p)
    .fetch_one(&mut **tx)
    .await?;
    query("INSERT INTO knowledge_events(project_id,doc_key,seq,version,actor_id,at_ms,action,reason,details,event_id,at_us)
           SELECT project_id,doc_key,$3,version,$4,$5,$6,$7,$8,$9,$10 FROM knowledge WHERE project_id=$1 AND doc_key=$2")
        .bind(p).bind(key).bind(seq).bind(scope.actor_id()).bind(at).bind(action).bind(reason).bind(details.to_string()).bind(&id).bind(us).execute(&mut **tx).await?;
    Ok((id, us))
}

async fn save(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    r: &Record,
    v: i64,
    action: &str,
    reason: &str,
    details: Value,
) -> Result<Document> {
    let p = scope.project_id();
    let key = &r.key;
    let archived = action == "archived";
    let sql = "INSERT INTO knowledge(project_id,doc_key,title,body,outline,summary,tags,version,
        body_bytes,lines,created_ms,updated_ms,archived,record_id,updated_us)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11,$12,$13,$14)
        ON CONFLICT(project_id,doc_key) DO UPDATE SET title=excluded.title,body=excluded.body,
        summary=excluded.summary,tags=excluded.tags,outline=excluded.outline,version=excluded.version,
        body_bytes=excluded.body_bytes,lines=excluded.lines,updated_ms=excluded.updated_ms,updated_us=excluded.updated_us,archived=excluded.archived
        WHERE knowledge.version=excluded.version-1 RETURNING record_id";
    let us = micros()?;
    let at = us / 1000;
    let id: Option<String> = query_scalar(sql)
        .bind(p)
        .bind(key)
        .bind(&r.title)
        .bind(&r.body)
        .bind(serde_json::to_string(&markdown::outline(&r.body))?)
        .bind(r.summary.as_deref().unwrap_or_default())
        .bind(serde_json::to_string(&r.tags)?)
        .bind(v)
        .bind(r.body.len() as i64)
        .bind(markdown::line_count(&r.body) as i64)
        .bind(at)
        .bind(i64::from(archived))
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(us)
        .fetch_optional(&mut **tx)
        .await?;
    let record_id = id
        .ok_or_else(|| crate::Error::from_code("key_exists"))?
        .parse()?;
    let (event_id, at_us) = event(tx, scope, key, action, reason, details).await?;
    let transition = matches!(action, "archived" | "restored");
    let text_version = if transition {
        query_scalar("SELECT text_version FROM knowledge_revisions WHERE project_id=$1 AND doc_key=$2 AND version=$3")
            .bind(p).bind(key).bind(v-1).fetch_one(&mut **tx).await?
    } else {
        v
    };
    query(
        "INSERT INTO knowledge_revisions(project_id,doc_key,version,snapshot,kind,text_version,event_id,revision_id,at_us)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(p)
    .bind(key)
    .bind(v)
    .bind(serde_json::to_string(r)?)
    .bind(action).bind(text_version).bind(event_id)
    .bind((!transition).then(||uuid::Uuid::new_v4().to_string())).bind(at_us)
    .execute(&mut **tx)
    .await?;
    if !matches!(action, "archived" | "restored") {
        search::index(tx, p, r).await?;
    }
    Ok(Document {
        key: key.clone(),
        record_id,
    })
}

pub(crate) async fn apply(
    tx: &mut Tx<'_>,
    engine: &Engine,
    id: &str,
    cmd: Mutation,
    access: &Access,
    effects: &mut Effects,
) -> Result<crate::KnowledgeChange> {
    use crate::{DocumentChange, KnowledgeChange as K};
    let scope = &engine.scope;
    let p = scope.project_id();
    match cmd {
        Mutation::Create {
            mut record,
            parents,
        } => {
            record.normalize()?;
            ensure!(
                parents.len() <= 100
                    && parents.iter().all(|key| valid_key(key))
                    && parents.iter().collect::<BTreeSet<_>>().len() == parents.len(),
                "invalid_parents"
            );
            for k in &parents {
                require_active(tx, p, k).await?;
            }
            effects
                .created
                .push(save(tx, scope, &record, 1, "created", "", Value::Null).await?);
            for parent in parents {
                graph::edge(tx, scope, &parent, &record.key, true, 0).await?;
                effects.edge(&parent, &record.key, true);
            }
            Ok(K::Create(DocumentChange {
                key: record.key,
                version: 1,
            }))
        }
        Mutation::Link {
            key,
            parent,
            add,
            version,
        } => {
            let result = graph::link(tx, scope, &key, &parent, add, version).await?;
            effects.edge(&parent, &key, add);
            Ok(K::Link(result))
        }
        Mutation::Archive {
            key,
            version,
            token,
            confirm,
        } => {
            let plan = graph::plan(tx, scope, &key, version, access).await?;
            plan.authorize(engine, tx, &mut effects.requirements, false)
                .await?;
            graph::archive(tx, scope, id, plan, &token, confirm, effects)
                .await
                .map(K::Archive)
        }
        Mutation::Import(request) => transfer::apply(tx, scope, *request, effects)
            .await
            .map(K::Import),
        Mutation::Restore { key, version } => {
            reactivate(tx, scope, &key, version, effects).await?;
            Ok(K::Restore(DocumentChange {
                key,
                version: version + 1,
            }))
        }
        other => {
            let (key, expected) = match &other {
                Mutation::Update { key, version, .. }
                | Mutation::RestoreRevision { key, version, .. } => (key.clone(), *version),
                _ => unreachable!(),
            };
            let (mut record, v, archived) = load(tx, p, &key).await?;
            crate::error::expect_version(crate::error::VersionTarget::Document, v, expected)?;
            ensure!(!archived, "state_conflict");
            let change = DocumentChange {
                key,
                version: v + 1,
            };
            let (action, reason, details, outcome) = match other {
                Mutation::Update { patch, reason, .. } => {
                    record.patch(patch)?;
                    ("updated", reason, Value::Null, K::Update(change))
                }
                Mutation::RestoreRevision { source, reason, .. } => {
                    ensure!(source > 0 && source < v, "invalid_revision");
                    record = revision(tx, p, &change.key, source).await?;
                    (
                        "revision_restored",
                        reason,
                        json!({"sourceVersion":source}),
                        K::RestoreRevision(change),
                    )
                }
                _ => unreachable!(),
            };
            ensure!(
                reason.chars().count() <= 1000 && !reason.contains('\0'),
                "invalid_reason"
            );
            save(tx, scope, &record, v + 1, action, &reason, details).await?;
            Ok(outcome)
        }
    }
}

pub(crate) async fn reactivate(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    key: &str,
    expected: i64,
    effects: &mut Effects,
) -> Result<()> {
    let (record, v, archived) = load(tx, scope.project_id(), key).await?;
    crate::error::expect_version(crate::error::VersionTarget::Document, v, expected)?;
    ensure!(archived, "state_conflict");
    effects
        .reactivated
        .push(save(tx, scope, &record, v + 1, "restored", "", Value::Null).await?);
    Ok(())
}

impl Engine {
    /// Preview a cascade without writing. Requires read and write permission, Manage
    /// on every affected endpoint and ManageProject when pins would be removed.
    /// A stale document version fails. Execution rechecks the opaque token and grants.
    pub async fn archive_preview(&self, key: &str, version: i64) -> Result<ArchivePlan> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let plan = graph::plan(&mut tx, &self.scope, key, version, &access).await?;
        let mut checks = crate::Requirements::default();
        self.require_permission(&mut tx, &mut checks, Permission::Write, true)
            .await?;
        plan.authorize(self, &mut tx, &mut checks, true).await?;
        tx.commit().await?;
        Ok(plan)
    }
}

/// Resolve a document at a project sequence boundary, including transitions
/// that changed archive state without creating a new text revision.
pub(crate) async fn binding_at(
    tx: &mut Tx<'_>,
    p: &str,
    key: &str,
    seq: i64,
) -> Result<(String, i64, i64, bool)> {
    let (record_id, version, text_version, kind): (String, i64, i64, String) = query_as(
        "SELECT k.record_id,r.version,r.text_version,r.kind FROM knowledge k
         JOIN knowledge_revisions r USING(project_id,doc_key)
         JOIN knowledge_events e USING(project_id,doc_key,event_id)
         WHERE k.project_id=$1 AND k.doc_key=$2 AND e.seq<=$3 ORDER BY e.seq DESC LIMIT 1",
    )
    .bind(p)
    .bind(key)
    .bind(seq)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| crate::Error::from_code("invalid_knowledge_binding"))?;
    Ok((record_id, version, text_version, kind == "archived"))
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn scalar_and_byte_boundaries() -> Result<()> {
        let mut note = Record {
            key: "limit".into(),
            title: "🌱".repeat(160),
            body: "я".repeat(131072),
            summary: Some("".into()),
            ..Default::default()
        };
        note.normalize()?;
        assert_eq!(note.summary, None);
        note.title.push('x');
        let title = note.normalize().unwrap_err();
        assert_eq!(crate::error::Failure::from(&title).code, "invalid_title");
        note.title.pop();
        note.normalize()?;
        note.body.push('x');
        let body = note.normalize().unwrap_err();
        assert_eq!(crate::error::Failure::from(&body).code, "invalid_body");
        let absent: Patch = serde_json::from_value(json!({}))?;
        let cleared: Patch = serde_json::from_value(json!({"summary":null}))?;
        let blank: Patch = serde_json::from_value(json!({"summary":""}))?;
        assert_eq!(
            (absent.summary, cleared.summary, blank.summary),
            (None, Some(None), Some(Some(String::new())))
        );
        Ok(())
    }
}
