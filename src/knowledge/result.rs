//! Authorized projections. Serde keeps the flat fields used by the adapters.
use super::*;

/// One active listing or an ordered batch, available in every profile.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ReadResult {
    /// Active records without a visible parent.
    Root(Listing),
    /// All visible active records.
    Catalog(Listing),
    /// One outcome per requested key, including failures.
    Batch {
        /// Rows in request order, including rejected selectors.
        records: Vec<ReadRow>,
    },
}

/// A page in key order, counted after visibility checks.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// Visible entries in this page.
    pub records: Vec<ListEntry>,
    /// Total across all pages.
    pub total: usize,
    /// Opaque continuation, absent on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// Document header for an active or archived listing.
pub struct ListEntry {
    /// Document key within the project.
    pub key: String,
    /// Display title.
    pub title: String,
    /// Document state version for optimistic edits.
    pub version: i64,
    /// None when no summary was supplied.
    pub summary: Option<String>,
    /// Document tags in stored order.
    pub tags: Vec<String>,
    /// Visible active children.
    pub child_count: usize,
    /// Unix milliseconds.
    pub updated_at_ms: i64,
}

/// Active graph in key order.
#[derive(Debug, Serialize)]
pub struct Tree {
    /// All visible nodes, once per key.
    pub records: Vec<Node>,
}
#[derive(Debug, Serialize)]
/// One active document in a graph with potentially multiple parents.
pub struct Node {
    /// Document key within the project.
    pub key: String,
    /// Display title.
    pub title: String,
    /// Document state version for optimistic edits.
    pub version: i64,
    /// All visible parent keys, sorted.
    pub parents: Vec<String>,
}

/// A requested key, including when no document can be disclosed.
#[derive(Debug, Serialize)]
pub struct ReadRow {
    /// Original request key.
    pub key: String,
    #[serde(flatten)]
    /// Per-key success or refusal.
    pub outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
/// Match independently for every requested key.
pub enum Outcome {
    /// Current document version and requested projection.
    Found {
        /// Document state version for optimistic edits.
        version: i64,
        #[serde(flatten)]
        /// Authorized projection for this selector.
        view: DocumentView,
    },
    /// No version is disclosed for missing, archived or hidden keys, or bad pagination.
    Failed {
        /// Safe reason without revealing document state.
        error: ReadError,
    },
    /// A visible document with a rejected body selector.
    Rejected {
        /// Why this visible selection failed.
        error: SelectionError,
        /// Document state version for optimistic edits.
        version: i64,
        #[serde(rename = "totalLines")]
        /// Line count of the entire document.
        total_lines: i64,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
/// Failure without a disclosed version.
pub enum ReadError {
    /// Missing, archived or inaccessible.
    ResourceUnavailable,
    /// Requested page size outside 1 to 50.
    InvalidLimit,
    /// Restart the listing with current filters and permissions.
    InvalidCursor,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
/// Selector refusal for a visible document.
pub enum SelectionError {
    /// Document changed. Read the new version before selecting again.
    VersionConflict,
    /// Text or outline offset outside the available range.
    InvalidOffset,
    /// Invalid group of range selectors.
    InvalidSections,
    /// No heading with that title.
    HeadingNotFound,
    /// Multiple headings match. Select by line range.
    AmbiguousHeading,
    /// Requested lines exceed the document bounds.
    BodyRangeOutOfBounds,
}

/// Successful projection. The initial outline and its continuation share a shape.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum DocumentView {
    /// Header and visible graph summary.
    Metadata(Metadata),
    /// Version only, supplied by the enclosing outcome.
    Version {},
    /// Entire document.
    Full {
        /// Markdown and line count.
        body: FullText,
    },
    /// One page of text.
    Text {
        /// Follow next_char until absent.
        body: TextPage,
    },
    /// Initial or subsequent heading page.
    Outline(Outline),
    /// Selected excerpts.
    Sections {
        /// Merged line ranges in document order.
        sections: Vec<Excerpt>,
    },
    /// Visible incoming parent links.
    Parents(Relations<Neighbor>),
    /// Visible outgoing child links.
    Children(Relations<Neighbor>),
    /// Incoming Work references.
    References(Relations<Reference>),
}

/// Visibility-filtered counts and the first ten keys on each side.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// Display title.
    pub title: String,
    /// None if omitted or cleared.
    pub summary: Option<String>,
    /// Document tags in stored order.
    pub tags: Vec<String>,
    /// UTF-8 byte length.
    pub body_bytes: i64,
    /// Line count of the entire document.
    pub total_lines: i64,
    /// Unix milliseconds.
    pub created_at_ms: i64,
    /// Unix milliseconds.
    pub updated_at_ms: i64,
    /// Total visible neighbors on this side.
    pub parent_count: usize,
    /// Total visible neighbors on this side.
    pub child_count: usize,
    /// First ten visible keys at most.
    pub parents: Vec<String>,
    /// First ten visible keys at most.
    pub children: Vec<String>,
    /// Hints from current grants. Commands recheck authority.
    pub actions: Vec<Action>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
/// Action hint under current permissions, rechecked at execution.
pub enum Action {
    #[serde(rename = "knowledge_read")]
    /// Read content.
    Read,
    #[serde(rename = "knowledge_activity")]
    /// Inspect visible history.
    Activity,
    #[serde(rename = "knowledge_update")]
    /// Edit document fields.
    Update,
    #[serde(rename = "knowledge_link")]
    /// Change parent links.
    Link,
    #[serde(rename = "knowledge_archive")]
    /// Preview an archive.
    Archive,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// Unpaged Markdown response.
pub struct FullText {
    /// Full document text.
    pub content: String,
    /// Line count of the entire document.
    pub total_lines: i64,
}

/// Offsets are zero-based Unicode scalar counts, independent of UTF-8 width.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPage {
    /// Text beginning at char_offset.
    pub content: String,
    /// First Unicode scalar index, starting at zero.
    pub char_offset: usize,
    /// Next unread offset, absent at EOF.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_char: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// A page of Markdown headings in document order.
pub struct Outline {
    /// Next zero-based heading index, absent at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_heading: Option<usize>,
    /// Heading spans including nested sections.
    pub headings: Vec<Heading>,
    /// Line count of the entire document.
    pub total_lines: i64,
}

/// Inclusive, one-based line span including nested headings.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heading {
    /// Display text, possibly truncated.
    pub title: String,
    /// Markdown heading depth from one to six.
    pub level: u8,
    /// First included line, starting at one.
    pub start_line: usize,
    /// Last included line.
    pub end_line: usize,
    /// True for a display prefix. Select by lines instead of that prefix.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub title_truncated: bool,
}

/// A merged line range, one-based and inclusive.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Excerpt {
    /// First included line, starting at one.
    pub start_line: usize,
    /// Last included line.
    pub end_line: usize,
    /// Selected Markdown text.
    pub content: String,
}

/// Relations with a visible total across pages.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Relations<T> {
    /// Visible rows on this page.
    pub items: Vec<T>,
    /// Visible rows across all pages.
    pub total: usize,
    /// Opaque continuation, absent on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
/// Adjacent active document and link state.
pub struct Neighbor {
    /// Document key within the project.
    pub key: String,
    /// Edge version for unlinking, independent of document versions.
    pub version: i64,
}

/// An incoming Work reference.
#[derive(Debug)]
pub struct Reference {
    /// Source task number.
    pub item: i64,
    /// Stable link ID for removal.
    pub relation_id: String,
}
impl Serialize for Reference {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = s.serialize_struct("Reference", 4)?;
        row.serialize_field("item", &self.item)?;
        row.serialize_field("relationId", &self.relation_id)?;
        row.serialize_field("direction", "incoming")?;
        row.serialize_field("kind", "references")?;
        row.end()
    }
}

/// Immutable text revision and its original metadata.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Revision<B = String> {
    /// Text revision number, which can skip archive transitions.
    pub version: i64,
    /// Content recorded in this revision.
    pub record: Record<B>,
    /// Actor who made the change.
    pub actor_id: String,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// Text change that produced this revision.
    pub action: RevisionAction,
    /// Recorded history note, possibly empty.
    pub reason: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Changes that create text revisions.
pub enum RevisionAction {
    /// Initial content.
    Created,
    /// Content edit.
    Updated,
    /// Earlier text copied into a new revision.
    RevisionRestored,
}

/// One visible event. Links keep the current version. Archive transitions
/// advance the document version without producing a new text revision.
#[derive(Debug)]
pub struct Event {
    /// Project sequence number.
    pub id: i64,
    /// Stable event identifier.
    pub event_id: String,
    /// Document version associated with this event.
    pub version: i64,
    /// Actor who made the change.
    pub actor_id: String,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// Change with its visible details.
    pub action: EventAction,
    /// Recorded history note, possibly empty.
    pub reason: String,
}

/// A change and exactly the details disclosed for that change.
#[derive(Debug, PartialEq, Eq)]
pub enum EventAction {
    /// Initial content.
    Created,
    /// Content edit.
    Updated,
    /// Removed from active use.
    Archived,
    /// Returned from the archive.
    Restored,
    /// Historical content copied into a new version.
    RevisionRestored(Restoration),
    /// Parent added.
    Linked(EdgeChange),
    /// Parent removed.
    Unlinked(EdgeChange),
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
/// Provenance of restored text.
pub struct Restoration {
    /// Text revision copied into the new version.
    pub source_version: i64,
}

/// Visible parent and the resulting edge version.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EdgeChange {
    /// Visible parent document key.
    pub parent_key: String,
    /// Edge version after the change.
    pub edge_version: i64,
    // A preserve_order reader can open data written with sorted JSON keys.
    #[serde(skip)]
    version_first: bool,
}

impl EdgeChange {
    fn load(raw: &str) -> Result<Self> {
        let details = crate::input::json(raw.as_bytes())?;
        let Value::Object(fields) = &details else {
            bail!("invalid_knowledge_history")
        };
        let version_first = fields.keys().next().is_some_and(|k| k == "edgeVersion");
        let mut edge: Self = serde_json::from_value(details)?;
        edge.version_first = version_first;
        Ok(edge)
    }
}

impl PartialEq for EdgeChange {
    fn eq(&self, other: &Self) -> bool {
        self.parent_key == other.parent_key && self.edge_version == other.edge_version
    }
}
impl Eq for EdgeChange {}

impl Serialize for EdgeChange {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = s.serialize_struct("EdgeChange", 2)?;
        if self.version_first {
            row.serialize_field("edgeVersion", &self.edge_version)?;
            row.serialize_field("parentKey", &self.parent_key)?;
        } else {
            row.serialize_field("parentKey", &self.parent_key)?;
            row.serialize_field("edgeVersion", &self.edge_version)?;
        }
        row.end()
    }
}

impl EventAction {
    pub(super) fn load(action: &str, raw: &str) -> Result<Self> {
        Ok(match action {
            "linked" => Self::Linked(EdgeChange::load(raw)?),
            "unlinked" => Self::Unlinked(EdgeChange::load(raw)?),
            "revision_restored" => Self::RevisionRestored(serde_json::from_str(raw)?),
            other => {
                serde_json::from_str::<()>(raw)?;
                match other {
                    "created" => Self::Created,
                    "updated" => Self::Updated,
                    "archived" => Self::Archived,
                    "restored" => Self::Restored,
                    _ => bail!("invalid_knowledge_history"),
                }
            }
        })
    }
}

// Keep reason between action and details for the ordered terminal renderer.
impl Serialize for Event {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use EventAction::*;
        use serde::ser::SerializeStruct;
        let mut row = s.serialize_struct("Event", 8)?;
        row.serialize_field("id", &self.id)?;
        row.serialize_field("eventId", &self.event_id)?;
        row.serialize_field("version", &self.version)?;
        row.serialize_field("actorId", &self.actor_id)?;
        row.serialize_field("atMs", &self.at_ms)?;
        let action = match self.action {
            Created => "created",
            Updated => "updated",
            Archived => "archived",
            Restored => "restored",
            RevisionRestored(_) => "revision_restored",
            Linked(_) => "linked",
            Unlinked(_) => "unlinked",
        };
        row.serialize_field("action", action)?;
        row.serialize_field("reason", &self.reason)?;
        match &self.action {
            Linked(edge) | Unlinked(edge) => row.serialize_field("details", edge)?,
            RevisionRestored(source) => row.serialize_field("details", source)?,
            Created | Updated | Archived | Restored => row.serialize_field("details", &())?,
        }
        row.end()
    }
}

impl ReadResult {
    /// Extract the only row for single-record adapters. Lists and other batch sizes fail.
    pub fn into_single(self) -> Result<ReadRow> {
        if let Self::Batch { mut records } = self
            && records.len() == 1
        {
            return Ok(records.remove(0));
        }
        bail!("invalid_batch")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_details_follow_the_readers_json_order() -> Result<()> {
        for raw in [
            r#"{"edgeVersion":1,"parentKey":"p"}"#,
            r#"{"parentKey":"p","edgeVersion":1}"#,
        ] {
            let edge = EdgeChange::load(raw)?;
            let original: Value = serde_json::from_str(raw)?;
            assert_eq!(
                serde_json::to_value(&edge)?.to_string(),
                original.to_string()
            );
            assert_eq!((edge.parent_key.as_str(), edge.edge_version), ("p", 1));
        }
        assert!(EdgeChange::load(r#"{"parentKey":"p"}"#).is_err());
        Ok(())
    }
}
