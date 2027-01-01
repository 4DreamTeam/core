//! Project reads and revision history, available without optional features.
//!
//! [Project] is the editable state. [Resume] includes live document titles and
//! scoped identities. [Revision] compares recorded pins with current documents.
//! A [RestorePlan] describes proposed changes. Execution checks access again.
use crate::Result;
use crate::{
    Effects, Engine, ExecutionContext, Permission, Requirements, Tx,
    knowledge::{self, Access, Level},
    valid_key,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use sqlx::{query, query_as, query_scalar};
use std::collections::BTreeMap;
mod history;
pub(crate) mod integrity;
mod restore;
mod resume;
pub use history::{History, KnowledgeBinding, Origin, Revision, RevisionMetadata};
pub(crate) use restore::Restore;
pub use restore::RestorePlan;
pub use resume::{PinnedDocument, ProjectSummary, RecentDocument, Resume};
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(doc, doc = "A pinned Knowledge key in the shared Project revision.")]
pub struct ImportantKnowledge {
    #[schemars(
        length(min = 1, max = 80),
        regex(pattern = r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
    )]
    #[cfg_attr(doc, doc = "Active readable document key.")]
    pub key: String,
    #[schemars(range(max = 4))]
    #[cfg_attr(doc, doc = "Zero-based position in the list of up to five pins.")]
    pub position: u8,
}

// Missing fields leave state unchanged. Explicit null is never a patch.
pub(crate) fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Partial Project update. None keeps a field. Empty text clears brief or instructions, an empty vector removes all pins."
)]
pub struct ProjectPatch {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "New nonblank display name.")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "bool")]
    #[cfg_attr(doc, doc = "Default for future tasks that omit their own setting.")]
    pub require_review_by_default: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String", length(max = 4000))]
    #[cfg_attr(doc, doc = "Project description, up to 4000 characters.")]
    pub brief: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String", length(min = 2, max = 35))]
    #[cfg_attr(doc, doc = "Language tag such as en or pt-BR.")]
    pub language: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String", length(max = 16000))]
    #[cfg_attr(doc, doc = "Agent instructions, up to 16000 characters.")]
    pub user_instructions: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Vec<ImportantKnowledge>", length(max = 5))]
    #[cfg_attr(doc, doc = "Entire replacement list including ordering.")]
    pub important_knowledge: Option<Vec<ImportantKnowledge>>,
}

impl std::str::FromStr for ProjectPatch {
    type Err = crate::Error;
    fn from_str(raw: &str) -> Result<Self> {
        crate::input::parse(crate::input::json(raw.as_bytes())?)
    }
}

fn valid_language(value: &str) -> bool {
    let mut parts = value.split('-');
    let first = parts.next().unwrap_or_default();
    value.len() <= 35
        && (2..=8).contains(&first.len())
        && first.bytes().all(|ch| ch.is_ascii_alphabetic())
        && parts
            .all(|v| (1..=8).contains(&v.len()) && v.bytes().all(|ch| ch.is_ascii_alphanumeric()))
}

/// Project fields at one version, filtered by current document access.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    /// Shared Project version, starting at 1.
    pub version: i64,
    /// Display name.
    pub name: String,
    /// Project description, possibly empty.
    pub brief: String,
    /// Language tag for the project.
    pub language: String,
    /// Instructions for agents, possibly empty.
    pub user_instructions: String,
    /// Visible pins in position order. Replacing pins requires access to the full list.
    pub important_knowledge: Vec<ImportantKnowledge>,
    /// Default review requirement for newly created tasks.
    pub require_review_by_default: bool,
}

/// A field tracked by Project history and restore previews.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    /// Display name.
    Name,
    /// Project description.
    Brief,
    /// Project language.
    Language,
    /// Agent instructions.
    UserInstructions,
    /// Pinned keys or their order.
    ImportantKnowledge,
    /// Default review requirement.
    RequireReviewByDefault,
}

// Schema 8 stores a list of strings. Serde's default enum decoder would also
// accept single-key objects, losing the distinction between malformed JSON
// shapes and a well-formed list of incorrect field names.
fn read_fields(raw: &str, initial: bool) -> Result<Vec<Field>> {
    use serde::de::value::{Error, StringDeserializer};
    let names: Vec<String> = serde_json::from_str(raw)?;
    names
        .into_iter()
        .map(|name| {
            Field::deserialize(StringDeserializer::<Error>::new(name)).map_err(|_| {
                if initial {
                    crate::Error::from_code("invalid_initial_project")
                } else {
                    crate::Error::from_code("invalid_project_change")
                }
            })
        })
        .collect()
}

const FIELDS: [Field; 6] = [
    Field::Name,
    Field::Brief,
    Field::Language,
    Field::UserInstructions,
    Field::ImportantKnowledge,
    Field::RequireReviewByDefault,
];
impl ProjectPatch {
    fn contains(&self, field: Field) -> bool {
        match field {
            Field::Name => self.name.is_some(),
            Field::Brief => self.brief.is_some(),
            Field::Language => self.language.is_some(),
            Field::UserInstructions => self.user_instructions.is_some(),
            Field::ImportantKnowledge => self.important_knowledge.is_some(),
            Field::RequireReviewByDefault => self.require_review_by_default.is_some(),
        }
    }
}

// A patch can include unchanged values. A restore can affect any field.
// Consume each candidate once, in the same order as changed_fields.
pub(crate) fn valid_changes(fields: &[Field], patch: Option<&ProjectPatch>) -> bool {
    let mut candidates = FIELDS
        .into_iter()
        .filter(|&f| patch.is_none_or(|p| p.contains(f)));
    fields.iter().all(|field| candidates.any(|f| f == *field))
}

impl Project {
    /// Check initial local settings before creating a directory or database.
    pub fn validate_initial(name: &str, brief: &str) -> Result<()> {
        ensure!(crate::valid_text(name, 256), "invalid_name");
        ensure!(
            !brief.contains('\0') && brief.chars().count() <= 4000,
            "invalid_brief"
        );
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        Self::validate_initial(&self.name, &self.brief)?;
        ensure!(valid_language(&self.language), "invalid_language");
        ensure!(
            !self.user_instructions.contains('\0')
                && self.user_instructions.chars().count() <= 16000,
            "invalid_user_instructions"
        );
        let refs = &self.important_knowledge;
        ensure!(
            refs.len() <= 5
                && refs.iter().enumerate().all(|(i, r)| valid_key(&r.key)
                    && r.position <= 4
                    && refs[..i]
                        .iter()
                        .all(|prev| prev.position < r.position && prev.key != r.key)),
            "invalid_important_knowledge"
        );
        Ok(())
    }

    fn changed_fields(&self, old: &Self) -> Vec<Field> {
        let changed = [
            self.name != old.name,
            self.brief != old.brief,
            self.language != old.language,
            self.user_instructions != old.user_instructions,
            self.important_knowledge != old.important_knowledge,
            self.require_review_by_default != old.require_review_by_default,
        ];
        FIELDS
            .into_iter()
            .zip(changed)
            .filter_map(|(f, c)| c.then_some(f))
            .collect()
    }

    fn require_links(&self, checks: &mut Requirements) {
        for link in &self.important_knowledge {
            checks.need(&link.key, Level::Read);
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    record_id: String,
    version: i64,
}
type Bindings = BTreeMap<String, Binding>;

struct NewRevision<'a> {
    origin: &'static str,
    reason: &'a str,
    mutation: Option<&'a str>,
    restored_from: Option<i64>,
}

async fn append(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    state: &Project,
    fields: &[Field],
    rev: NewRevision<'_>,
) -> Result<()> {
    state.validate()?;
    let p = scope.project_id();
    let mut bindings = Bindings::new();
    for link in &state.important_knowledge {
        let (record_id,version)=query_as(
            "SELECT record_id,version FROM knowledge WHERE project_id=$1 AND doc_key=$2 AND archived=0",
        )
        .bind(p)
        .bind(&link.key)
        .fetch_one(&mut **tx).await?;
        bindings.insert(link.key.clone(), Binding { record_id, version });
    }
    // Sequence, unlike wall time, orders Knowledge events within the project lock.
    query(
        "INSERT INTO project_revisions(project_id,version,actor_id,changed_at_ms,origin,reason,
            mutation_id,restored_from,changed_fields,snapshot,bindings,knowledge_seq)
         SELECT project_id,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,generation FROM projects WHERE project_id=$1",
    )
    .bind(p)
    .bind(state.version)
    .bind(scope.actor_id())
    .bind(crate::time::millis()?)
    .bind(rev.origin)
    .bind(rev.reason)
    .bind(rev.mutation)
    .bind(rev.restored_from)
    .bind(serde_json::to_string(fields)?)
    .bind(serde_json::to_string(state)?)
    .bind(serde_json::to_string(&bindings)?)
    .execute(&mut **tx).await?;
    Ok(())
}

pub(crate) async fn initialize(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    name: &str,
    brief: &str,
    language: &str,
) -> Result<()> {
    let initial = Project {
        version: 1,
        name: name.into(),
        brief: brief.into(),
        language: language.into(),
        user_instructions: String::new(),
        important_knowledge: vec![],
        require_review_by_default: false,
    };
    append(
        tx,
        scope,
        &initial,
        &FIELDS,
        NewRevision {
            origin: "init",
            reason: "",
            mutation: None,
            restored_from: None,
        },
    )
    .await
}

pub(crate) async fn load(tx: &mut Tx<'_>, p: &str, version: Option<i64>) -> Result<Project> {
    let (stored,raw):(i64,String)=match version {
        Some(v)=>query_as(
            "SELECT version,snapshot FROM project_revisions WHERE project_id=$1 AND version=$2",
        ).bind(p).bind(v).fetch_one(&mut **tx).await?,
        None=>query_as(
            "SELECT version,snapshot FROM project_revisions WHERE project_id=$1 ORDER BY version DESC LIMIT 1",
        ).bind(p).fetch_one(&mut **tx).await?,
    };
    let project: Project = serde_json::from_str(&raw)?;
    ensure!(project.version == stored, "invalid_project_history");
    Ok(project)
}

fn validate_reason(reason: &str) -> Result<()> {
    ensure!(
        (reason.is_empty() || !reason.trim().is_empty())
            && !reason.contains('\0')
            && reason.chars().count() <= 1000,
        "invalid_reason"
    );
    Ok(())
}

async fn current(tx: &mut Tx<'_>, p: &str, expected: i64) -> Result<Project> {
    ensure!(
        (1..=9_007_199_254_740_991).contains(&expected),
        "invalid_version"
    );
    let old = load(tx, p, None).await?;
    crate::error::expect_version(crate::error::VersionTarget::Project, old.version, expected)?;
    Ok(old)
}

async fn save(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    old: &Project,
    mut state: Project,
    rev: NewRevision<'_>,
) -> Result<crate::ProjectChange> {
    let fields = state.changed_fields(old);
    let changed = !fields.is_empty();
    state.version = old.version;
    if changed {
        state.version += 1;
        append(tx, scope, &state, &fields, rev).await?;
    }
    Ok(crate::ProjectChange {
        version: state.version,
        changed,
        changed_fields: fields,
    })
}

impl Engine {
    pub(super) async fn visible_project(
        &self,
        tx: &mut Tx<'_>,
        access: &Access,
    ) -> Result<Project> {
        let mut state = load(tx, self.scope.project_id(), None).await?;
        state
            .important_knowledge
            .retain(|r| access.can(&r.key, Level::Read));
        Ok(state)
    }

    /// Read the current editable state with Read permission. Inaccessible pins
    /// are omitted. Use [Self::resume] for identities, titles and task counts.
    pub async fn project(&self) -> Result<Project> {
        self.project_read_with(async |_, _, project, _| Ok(project))
            .await
    }

    pub(super) async fn update_project(
        &self,
        tx: &mut Tx<'_>,
        id: &str,
        version: i64,
        reason: String,
        patch: ProjectPatch,
        checks: &mut Requirements,
    ) -> Result<crate::ProjectChange> {
        validate_reason(&reason)?;
        let old = current(tx, self.scope.project_id(), version).await?;
        ensure!(FIELDS.into_iter().any(|f| patch.contains(f)), "empty_patch");
        let mut state = old.clone();
        if let Some(v) = patch.name {
            state.name = v;
        }
        if let Some(v) = patch.brief {
            state.brief = v;
        }
        if let Some(v) = patch.language {
            state.language = v;
        }
        if let Some(v) = patch.user_instructions {
            state.user_instructions = v;
        }
        if let Some(v) = patch.require_review_by_default {
            state.require_review_by_default = v;
        }
        if let Some(mut refs) = patch.important_knowledge {
            refs.sort_by_key(|r| r.position);
            state.important_knowledge = refs;
            // A filtered projection must never be used to replace the full list.
            old.require_links(checks);
            state.require_links(checks);
            checks.check(&self.visibility(tx).await?)?;
        }
        save(
            tx,
            &self.scope,
            &old,
            state,
            NewRevision {
                origin: "update",
                reason: &reason,
                mutation: Some(id),
                restored_from: None,
            },
        )
        .await
    }
}

pub(crate) async fn unpin(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    id: &str,
    removed: &[String],
) -> Result<()> {
    let old = load(tx, scope.project_id(), None).await?;
    let mut state = old.clone();
    state
        .important_knowledge
        .retain(|r| !removed.contains(&r.key));
    save(
        tx,
        scope,
        &old,
        state,
        NewRevision {
            origin: "archive",
            reason: "Knowledge archive",
            mutation: Some(id),
            restored_from: None,
        },
    )
    .await?;
    Ok(())
}
