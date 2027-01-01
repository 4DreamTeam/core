//! Shared request schemas. No transport or session state.
use crate::{ImportantKnowledge, ProjectPatch, knowledge::Patch, project::present, work};
#[cfg(doc)]
macro_rules! field_help {
    (expected_version) => {
        "Expected counter for the target (edge version for Edge, task version for Work)."
    };
    (source_version) => {
        "Historical project revision to preview."
    };
    (key) => {
        "Project-local document key."
    };
    (title) => {
        "New display title."
    };
    (summary) => {
        "Optional short description."
    };
    (body) => {
        "Markdown text, empty by default."
    };
    (tags) => {
        "Initial tags in display order."
    };
    (parent_keys) => {
        "Writable parent keys, empty for a root."
    };
    (client_mutation_id) => {
        "Stable request ID for identical retries."
    };
    (reason) => {
        "History note, empty by default."
    };
    (patch) => {
        "Selected document fields."
    };
    (action) => {
        "Operation to dispatch for this target."
    };
    (parent_key) => {
        "Parent document key."
    };
    (item) => {
        "Project-local task number."
    };
}
macro_rules! args {
    ($name:ident {$($(#[$attr:meta])* $field:ident:$ty:ty),*}) => {
        #[derive(serde::Deserialize,schemars::JsonSchema)]
        #[serde(rename_all="camelCase",deny_unknown_fields)]
        #[cfg_attr(doc, doc = concat!("Named adapter request for ", stringify!($name), "."))]
        pub struct $name {
            $(
                $(#[$attr])*
                #[cfg_attr(doc, doc = field_help!($field))]
                pub $field: $ty,
            )*
        }
    };
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Optional resume projection.")]
pub enum View {
    #[cfg_attr(doc, doc = "Full editable project fields.")]
    Project,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[cfg_attr(doc, doc = "Resume request for a preselected project.")]
pub struct Resume {
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "View")]
    #[cfg_attr(doc, doc = "None requests the working context.")]
    pub view: Option<View>,
}

// Serde structs accept positional arrays as well as maps. Project commands
// require named fields, including inside each pin.
pub(crate) fn patch_object<'de, D, T>(input: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    use serde::{Deserialize, de::Error};
    let value = serde_json::Value::deserialize(input)?;
    if !value.is_object()
        || value["importantKnowledge"]
            .as_array()
            .is_some_and(|refs| refs.iter().any(|r| !r.is_object()))
    {
        return Err(D::Error::custom("invalid_patch"));
    }
    serde_json::from_value(value).map_err(D::Error::custom)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Restricted MCP update. Convert through command to validate the reason."
)]
pub struct AgentUpdate {
    #[schemars(range(min = 1, max = 9007199254740991_i64))]
    #[cfg_attr(doc, doc = "Expected shared Project version.")]
    pub expected_version: i64,
    #[schemars(length(min = 1, max = 1000))]
    #[cfg_attr(doc, doc = "Required nonblank history note.")]
    pub reason: String,
    #[schemars(length(min = 1, max = 128))]
    #[cfg_attr(
        doc,
        doc = "Stable ID for identical retries by this actor in this project."
    )]
    pub client_mutation_id: String,
    #[serde(deserialize_with = "patch_object")]
    #[schemars(with = "AgentPatch")]
    #[cfg_attr(doc, doc = "Editable context fields only.")]
    pub patch: AgentPatch,
}

/// MCP has a closed subset of Project fields, both in the schema and on input.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentPatch {
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "String", length(max = 4000))]
    #[cfg_attr(doc, doc = "New project description or None to keep.")]
    pub brief: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "String", length(max = 16000))]
    #[cfg_attr(doc, doc = "New instructions or None to keep.")]
    pub user_instructions: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Vec<ImportantKnowledge>", length(max = 5))]
    #[cfg_attr(
        doc,
        doc = "Replace all pins, including positions. None keeps the list."
    )]
    pub important_knowledge: Option<Vec<ImportantKnowledge>>,
}

impl AgentUpdate {
    #[cfg_attr(
        doc,
        doc = "Return the ID and restricted command or invalid_reason for blank text."
    )]
    pub fn command(self) -> crate::Result<(String, crate::Command)> {
        ensure!(!self.reason.trim().is_empty(), "invalid_reason");
        Ok((
            self.client_mutation_id,
            crate::Command::UpdateProject {
                version: self.expected_version,
                reason: self.reason,
                patch: ProjectPatch {
                    brief: self.patch.brief,
                    user_instructions: self.patch.user_instructions,
                    important_knowledge: self.patch.important_knowledge,
                    ..Default::default()
                },
            },
        ))
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Full Project update request for authorized adapters.")]
pub struct UpdateProject {
    #[cfg_attr(
        doc,
        doc = "Stable ID for identical retries by this actor in this project."
    )]
    pub client_mutation_id: String,
    #[cfg_attr(doc, doc = "Expected shared Project version.")]
    pub expected_version: i64,
    #[serde(default)]
    #[cfg_attr(doc, doc = "History note, empty by default.")]
    pub reason: String,
    #[serde(deserialize_with = "patch_object")]
    #[schemars(with = "ProjectPatch")]
    #[cfg_attr(doc, doc = "Selected Project fields.")]
    pub patch: ProjectPatch,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Apply a previewed Project restoration.")]
pub struct RestoreProject {
    #[cfg_attr(
        doc,
        doc = "Stable ID for identical retries by this actor in this project."
    )]
    pub client_mutation_id: String,
    #[cfg_attr(doc, doc = "Expected shared Project version.")]
    pub expected_version: i64,
    #[cfg_attr(doc, doc = "Project revision to copy.")]
    pub source_version: i64,
    #[cfg_attr(doc, doc = "Token from the matching preview.")]
    pub token: String,
    #[serde(default)]
    #[cfg_attr(doc, doc = "Explicit consent to reactivate missing archived pins.")]
    pub return_archived: bool,
    #[serde(default)]
    #[cfg_attr(doc, doc = "History note, empty by default.")]
    pub reason: String,
}
args!(PreviewRestore {
    expected_version: i64,
    source_version: i64
});

args!(NewNote { key:String,title:String,summary:Option<String>,#[serde(default)] body:String,#[serde(default)] tags:Vec<String>,#[serde(default)] parent_keys:Vec<String>,client_mutation_id:String });
args!(Edit {
    key: String,
    expected_version: i64,
    #[serde(default)]
    reason: String,
    patch: Patch,
    client_mutation_id: String
});
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Direction of the link edit.")]
pub enum EdgeAction {
    #[cfg_attr(doc, doc = "Attach a parent.")]
    Add,
    #[cfg_attr(doc, doc = "Detach a parent.")]
    Remove,
}
args!(Edge {
    action: EdgeAction,
    key: String,
    parent_key: String,
    expected_version: i64,
    client_mutation_id: String
});
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Flattened adapter input for task creation.")]
pub struct NewTask {
    #[cfg_attr(doc, doc = "Stable request identifier for retries.")]
    pub client_mutation_id: String,
    #[serde(flatten)]
    #[cfg_attr(doc, doc = "Initial task definition.")]
    pub task: work::Create,
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[cfg_attr(doc, doc = "Ordered batch of task selectors.")]
pub struct GetTasks {
    #[schemars(length(min = 1, max = 10))]
    #[cfg_attr(
        doc,
        doc = "One to ten requests including repeated task numbers for different views."
    )]
    pub items: Vec<work::Request>,
}
args!(Relation {
    action: work::Relation,
    client_mutation_id: String
});
args!(Execute {
    item: i64,
    expected_version: i64,
    action: work::Execute,
    client_mutation_id: String
});
args!(Plan {
    item: i64,
    expected_version: i64,
    action: work::Plan,
    client_mutation_id: String
});
args!(Blocker {
    item: i64,
    expected_version: i64,
    action: work::Blocker,
    client_mutation_id: String
});
args!(TaskArchive {
    item: i64,
    expected_version: i64,
    action: work::Archive,
    client_mutation_id: String
});

use crate::Result;
use crate::{
    Engine,
    knowledge::{self, Mutation as K},
};

use work::Material;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(
    tag = "action",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[schemars(extend("type"="object"))]
#[cfg_attr(
    doc,
    doc = "Inspect document events and text revisions or prepare a restore."
)]
pub enum History {
    #[cfg_attr(doc, doc = "Page visible events newest first.")]
    List {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 50, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Opaque cursor or None for the first page.")]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Load a historical text revision.")]
    GetRevision {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[cfg_attr(doc, doc = "Text version from history.")]
        version: i64,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize")]
        #[cfg_attr(doc, doc = "Optional zero-based Unicode scalar index for paged text.")]
        char_offset: Option<usize>,
    },
    #[cfg_attr(doc, doc = "Copy a historical revision.")]
    Restore {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[cfg_attr(doc, doc = "Source text version.")]
        source_version: i64,
        #[cfg_attr(doc, doc = "Expected current document version.")]
        expected_version: i64,
        #[cfg_attr(
            doc,
            doc = "Stable ID for identical retries by this actor in this project."
        )]
        client_mutation_id: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "History note, empty by default.")]
        reason: String,
    },
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(
    tag = "action",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[schemars(extend("type"="object"))]
#[cfg_attr(doc, doc = "Inspect or change the document archive.")]
pub enum Archive {
    #[cfg_attr(doc, doc = "List visible archived documents.")]
    List {
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "usize", transform = crate::pagination::limit_schema)]
        #[cfg_attr(doc, doc = "Page size from 1 to 50, default 20.")]
        limit: Option<usize>,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Opaque cursor or None for the first page.")]
        after: Option<String>,
    },
    #[cfg_attr(doc, doc = "Review the effects before requesting an archive.")]
    Preview {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[cfg_attr(doc, doc = "Expected current document version.")]
        expected_version: i64,
    },
    #[cfg_attr(doc, doc = "Apply the matching preview.")]
    Archive {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[cfg_attr(doc, doc = "Expected current document version.")]
        expected_version: i64,
        #[cfg_attr(doc, doc = "Unmodified preview token.")]
        token: String,
        #[cfg_attr(
            doc,
            doc = "Stable ID for identical retries by this actor in this project."
        )]
        client_mutation_id: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "bool")]
        #[cfg_attr(doc, doc = "Explicit true for cascades. False refuses the archive.")]
        confirm: Option<bool>,
    },
    #[cfg_attr(doc, doc = "Reactivate one archived document.")]
    Restore {
        #[cfg_attr(doc, doc = "Document key.")]
        key: String,
        #[cfg_attr(doc, doc = "Expected current document version.")]
        expected_version: i64,
        #[cfg_attr(
            doc,
            doc = "Stable ID for identical retries by this actor in this project."
        )]
        client_mutation_id: String,
    },
}

/// Reads finish with the scoped engine. Writes still need the host journal.
pub enum Prepared {
    #[cfg_attr(doc, doc = "Completed authorized projection.")]
    Read(PreparedRead),
    #[cfg_attr(
        doc,
        doc = "Request ID and command still awaiting authorization and commit."
    )]
    Write(String, K),
}
/// Transport-ready Knowledge responses, including paged historical text.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum PreparedRead {
    #[cfg_attr(doc, doc = "Document event page.")]
    History(crate::Page<knowledge::Event>),
    #[cfg_attr(doc, doc = "Complete revision.")]
    Revision(knowledge::Revision),
    #[cfg_attr(doc, doc = "Revision with a page of text.")]
    Text(knowledge::Revision<knowledge::TextPage>),
    #[cfg_attr(doc, doc = "Archived records.")]
    Archive(knowledge::Listing),
    #[cfg_attr(doc, doc = "Archive impact for confirmation.")]
    Preview {
        #[cfg_attr(doc, doc = "Plan to inspect before submitting.")]
        preview: knowledge::ArchivePlan,
    },
}
impl History {
    #[cfg_attr(
        doc,
        doc = "Read under current grants or return an unexecuted restore command."
    )]
    pub async fn prepare(self, engine: &Engine) -> Result<Prepared> {
        Ok(match self {
            Self::List { key, limit, after } => Prepared::Read(PreparedRead::History(
                engine
                    .knowledge_history(&key, limit, after.as_deref())
                    .await?,
            )),
            Self::GetRevision {
                key,
                version,
                char_offset,
            } => {
                let revision = engine.knowledge_revision(&key, version).await?;
                Prepared::Read(if let Some(offset) = char_offset {
                    let body = knowledge::text_page(&revision.record.body, offset)?;
                    PreparedRead::Text(knowledge::Revision {
                        record: knowledge::Record {
                            body,
                            key: revision.record.key,
                            title: revision.record.title,
                            tags: revision.record.tags,
                            summary: revision.record.summary,
                        },
                        version: revision.version,
                        actor_id: revision.actor_id,
                        at_ms: revision.at_ms,
                        action: revision.action,
                        reason: revision.reason,
                    })
                } else {
                    PreparedRead::Revision(revision)
                })
            }
            Self::Restore {
                key,
                expected_version: version,
                source_version: source,
                reason,
                client_mutation_id: id,
            } => Prepared::Write(
                id,
                K::RestoreRevision {
                    key,
                    version,
                    source,
                    reason,
                },
            ),
        })
    }
}
impl Archive {
    #[cfg_attr(
        doc,
        doc = "Read the list or preview, or prepare a write for the host to commit."
    )]
    pub async fn prepare(self, engine: &Engine) -> Result<Prepared> {
        Ok(match self {
            Self::List { limit, after } => Prepared::Read(PreparedRead::Archive(
                engine.archive_list(limit, after.as_deref()).await?,
            )),
            Self::Preview {
                key,
                expected_version,
            } => Prepared::Read(PreparedRead::Preview {
                preview: engine.archive_preview(&key, expected_version).await?,
            }),
            Self::Archive {
                key,
                expected_version: version,
                token,
                confirm,
                client_mutation_id: id,
            } => {
                ensure!(confirm != Some(false), "archive_declined");
                Prepared::Write(
                    id,
                    K::Archive {
                        key,
                        version,
                        token,
                        confirm,
                    },
                )
            }
            Self::Restore {
                key,
                expected_version: version,
                client_mutation_id: id,
            } => Prepared::Write(id, K::Restore { key, version }),
        })
    }
}
impl NewNote {
    #[cfg_attr(doc, doc = "Prepare creation without executing it.")]
    pub fn prepare(self) -> Prepared {
        let Self {
            key,
            title,
            summary,
            body,
            tags,
            parent_keys: parents,
            client_mutation_id: id,
        } = self;
        Prepared::Write(
            id,
            K::Create {
                record: knowledge::Record {
                    key,
                    title,
                    summary,
                    body,
                    tags,
                },
                parents,
            },
        )
    }
}
impl Edit {
    #[cfg_attr(
        doc,
        doc = "Reject conflicting body edits before preparing the update."
    )]
    pub fn prepare(self) -> Result<Prepared> {
        let Self {
            key,
            expected_version: version,
            patch,
            reason,
            client_mutation_id: id,
        } = self;
        ensure!(
            patch.body.is_none() || patch.body_patch.is_none(),
            "body_and_patch"
        );
        Ok(Prepared::Write(
            id,
            K::Update {
                key,
                version,
                patch,
                reason,
            },
        ))
    }
}
impl Edge {
    #[cfg_attr(
        doc,
        doc = "Translate the requested parent link change without executing it."
    )]
    pub fn prepare(self) -> Prepared {
        let Self {
            key,
            parent_key: parent,
            expected_version: version,
            action,
            client_mutation_id: id,
        } = self;
        Prepared::Write(
            id,
            K::Link {
                key,
                parent,
                version,
                add: matches!(action, EdgeAction::Add),
            },
        )
    }
}

// The wire envelope is distinct from the persisted Work event.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged, rename_all_fields = "camelCase", deny_unknown_fields)]
#[schemars(extend("type"="object"))]
#[cfg_attr(
    doc,
    doc = "Transport shape with a top-level version only for progress."
)]
pub enum Activity {
    #[cfg_attr(doc, doc = "Append an unversioned comment.")]
    Comment {
        #[cfg_attr(doc, doc = "Project-local task number.")]
        item: i64,
        #[cfg_attr(
            doc,
            doc = "Stable ID for identical retries by this actor in this project."
        )]
        client_mutation_id: String,
        #[cfg_attr(doc, doc = "Comment payload.")]
        action: Comment,
    },
    #[cfg_attr(doc, doc = "Advance progress with optimistic concurrency.")]
    Progress {
        #[cfg_attr(doc, doc = "Project-local task number.")]
        item: i64,
        #[cfg_attr(
            doc,
            doc = "Stable ID for identical retries by this actor in this project."
        )]
        client_mutation_id: String,
        #[cfg_attr(doc, doc = "Current task version.")]
        expected_version: i64,
        #[cfg_attr(doc, doc = "Progress payload without another version.")]
        action: Progress,
    },
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Comment action accepted by the adapters.")]
pub enum Comment {
    #[cfg_attr(doc, doc = "Add a note without changing task version.")]
    Comment {
        #[cfg_attr(doc, doc = "Comment text.")]
        body: String,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Supporting references, empty by default.")]
        materials: Vec<Material>,
    },
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[cfg_attr(doc, doc = "Progress action accepted by the adapters.")]
pub enum Progress {
    #[cfg_attr(doc, doc = "Record work performed.")]
    Progress {
        #[cfg_attr(doc, doc = "Description of progress.")]
        summary: String,
        #[schemars(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        #[cfg_attr(doc, doc = "Optional continuation instructions.")]
        next_step: Option<String>,
        #[serde(default)]
        #[cfg_attr(doc, doc = "Supporting references, empty by default.")]
        materials: Vec<Material>,
    },
}
impl Activity {
    #[cfg_attr(
        doc,
        doc = "Move the adapter version into the progress action exactly once."
    )]
    pub fn command(self) -> (String, work::Mutation) {
        match self {
            Self::Comment {
                item,
                client_mutation_id: id,
                action: Comment::Comment { body, materials },
            } => (
                id,
                work::Mutation::Activity {
                    item,
                    action: work::Activity::Comment { body, materials },
                },
            ),
            Self::Progress {
                item,
                client_mutation_id: id,
                expected_version,
                action:
                    Progress::Progress {
                        summary,
                        next_step,
                        materials,
                    },
            } => (
                id,
                work::Mutation::Activity {
                    item,
                    action: work::Activity::Progress {
                        summary,
                        next_step,
                        expected_version,
                        materials,
                    },
                },
            ),
        }
    }
}
