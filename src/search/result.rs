use super::*;
use crate::work::{SearchField, Status};

/// A visible match in the requested scope. Serialization derives the wire
/// reference from the same identifier that the caller reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchHit {
    /// A readable document.
    Knowledge(DocumentHit),
    /// A project task.
    Work(TaskHit),
}

/// Document metadata and the first matching body line, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentHit {
    /// Project-local document key.
    pub key: String,
    /// Current title.
    pub title: String,
    /// Document revision.
    pub version: i64,
    /// Whether the document is archived.
    pub archived: bool,
    /// True if matching required a spelling correction.
    pub approximate: bool,
    /// Absent when no body line contains a selected term.
    pub fragment: Option<DocumentFragment>,
}

/// A snippet from the document body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DocumentFragment {
    /// One-based body line.
    pub line: usize,
    /// Up to 200 Unicode scalar values from the trimmed line.
    pub text: String,
}

/// Task metadata and the first matching indexed field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskHit {
    /// Project-local task number.
    pub item: i64,
    /// Current title.
    pub title: String,
    /// Current lifecycle state.
    pub status: Status,
    /// Task version, independent of list order.
    pub version: i64,
    /// Whether the task is archived.
    pub archived: bool,
    /// True if matching required a spelling correction.
    pub approximate: bool,
    /// Absent when no individual line contains a selected term.
    pub fragment: Option<TaskFragment>,
}

/// A snippet from a task field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskFragment {
    /// One-based line in the field.
    pub line: usize,
    /// Up to 200 Unicode scalar values from the trimmed source line.
    pub text: String,
    /// Indexed field containing the snippet.
    pub field: SearchField,
    /// Zero-based snippet start computed on the normalized line in Unicode
    /// scalar values. This is neither a byte index nor the term position.
    pub offset: usize,
}

// CLI text follows insertion order when a host enables serde_json/preserve_order.
// Emit the derived reference immediately after the identifier in both variants.
impl Serialize for SearchHit {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(tag = "type", rename_all = "lowercase")]
        enum Reference<'a> {
            Knowledge { key: &'a str },
            Work { item: i64 },
        }
        use serde::ser::SerializeStruct;
        match self {
            Self::Knowledge(hit) => {
                let mut row = serializer.serialize_struct("DocumentHit", 7)?;
                row.serialize_field("key", &hit.key)?;
                row.serialize_field("ref", &Reference::Knowledge { key: &hit.key })?;
                row.serialize_field("title", &hit.title)?;
                row.serialize_field("version", &hit.version)?;
                row.serialize_field("archived", &hit.archived)?;
                row.serialize_field("approximate", &hit.approximate)?;
                row.serialize_field("fragment", &hit.fragment)?;
                row.end()
            }
            Self::Work(hit) => {
                let mut row = serializer.serialize_struct("TaskHit", 8)?;
                row.serialize_field("item", &hit.item)?;
                row.serialize_field("ref", &Reference::Work { item: hit.item })?;
                row.serialize_field("title", &hit.title)?;
                row.serialize_field("status", &hit.status)?;
                row.serialize_field("archived", &hit.archived)?;
                row.serialize_field("version", &hit.version)?;
                row.serialize_field("approximate", &hit.approximate)?;
                row.serialize_field("fragment", &hit.fragment)?;
                row.end()
            }
        }
    }
}
