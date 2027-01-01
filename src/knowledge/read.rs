use super::*;
use crate::Page;
use crate::pagination::{next, page};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Single document projection without pagination.")]
pub enum Mode {
    #[cfg_attr(doc, doc = "Summary, counts, visible neighbors and action hints.")]
    Metadata,
    /// The embedded host may request just a version without loading adjacency.
    #[serde(skip)]
    #[schemars(skip)]
    Version,
    #[cfg_attr(doc, doc = "Initial page of Markdown headings.")]
    Outline,
    #[cfg_attr(doc, doc = "Complete body within the batch response budget.")]
    Full,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Choose one initial projection or a version-bound body selector."
)]
pub enum Body {
    #[cfg_attr(doc, doc = "Initial projection.")]
    Mode(Mode),
    #[cfg_attr(doc, doc = "Read a page of text.")]
    Text {
        #[serde(rename = "expectedVersion")]
        #[cfg_attr(doc, doc = "Expected document version. Restart on a version conflict.")]
        version: i64,
        #[serde(rename = "charOffset")]
        #[cfg_attr(doc, doc = "Zero-based Unicode scalar offset.")]
        offset: usize,
    },
    #[cfg_attr(doc, doc = "Continue an outline.")]
    Headings {
        #[serde(rename = "expectedVersion")]
        #[cfg_attr(doc, doc = "Expected document version. Restart on a version conflict.")]
        version: i64,
        #[serde(rename = "headingOffset")]
        #[cfg_attr(doc, doc = "Zero-based heading index.")]
        offset: usize,
    },
    #[cfg_attr(doc, doc = "Read merged Markdown ranges.")]
    Selection {
        #[serde(rename = "expectedVersion")]
        #[cfg_attr(doc, doc = "Expected document version. Restart on a version conflict.")]
        version: i64,
        #[schemars(length(min = 1, max = 20))]
        #[cfg_attr(doc, doc = "One to twenty heading or line selectors.")]
        sections: Vec<Section>,
    },
}
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Page one relation independently of document content.")]
pub enum View {
    #[cfg_attr(doc, doc = "Active visible parents.")]
    Parents,
    #[cfg_attr(doc, doc = "Active visible children.")]
    Children,
    #[cfg_attr(doc, doc = "Incoming task references.")]
    References,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("not"=json!({"anyOf":[{"required":["body","view"]},{"required":["after"],"not":{"required":["view"]}},{"required":["limit"],"not":{"required":["view"]}}]})))]
#[cfg_attr(
    doc,
    doc = "Select one document. Body and relation view are mutually exclusive."
)]
pub struct Read {
    #[cfg_attr(doc, doc = "Project-local document key.")]
    pub key: String,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Body")]
    #[cfg_attr(
        doc,
        doc = "Content selector, metadata by default when no view is requested."
    )]
    pub body: Option<Body>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "View")]
    #[cfg_attr(doc, doc = "Optional relation to list instead of content.")]
    pub view: Option<View>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(doc, doc = "Cursor for this relation only, absent on the first page.")]
    pub after: Option<String>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "usize", transform = crate::pagination::limit_schema)]
    #[cfg_attr(doc, doc = "Relation page size from 1 to 50, default 20.")]
    pub limit: Option<usize>,
}
#[derive(Serialize, Deserialize, Default, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(doc, doc = "Choose the active documents to list.")]
pub enum List {
    #[default]
    #[cfg_attr(doc, doc = "No visible parent, the default.")]
    Root,
    #[cfg_attr(doc, doc = "All visible active documents.")]
    Catalog,
}
#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
#[schemars(extend("not"=json!({"required":["records"],"anyOf":[{"required":["view"]},{"required":["after"]},{"required":["limit"]}]})))]
#[cfg_attr(doc, doc = "Supply records for a batch or use listing fields alone.")]
pub struct ReadRequest {
    /// One entry per key. Split larger sets into batches of at most 10, including outlines.
    #[schemars(length(min = 1, max = 10))]
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<Read>")]
    pub records: Option<Vec<Read>>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "List")]
    #[cfg_attr(doc, doc = "Listing mode, roots by default.")]
    pub view: Option<List>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "usize", transform = crate::pagination::limit_schema)]
    #[cfg_attr(doc, doc = "Listing page size from 1 to 50, default 20.")]
    pub limit: Option<usize>,
    #[schemars(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[cfg_attr(
        doc,
        doc = "Opaque cursor for the same listing, absent on the first page."
    )]
    pub after: Option<String>,
}

pub(super) async fn listing(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    access: &Access,
    kind: &str,
    limit: Option<usize>,
    after: Option<&str>,
) -> Result<Listing> {
    let p = scope.project_id();
    let (start, n, tag) = page(tx, scope, access, kind, after, limit).await?;
    // Resolve roots and visibility before counting. Load potentially long summaries
    // and tags only for the returned page, never for the whole catalog.
    let mut keys: Vec<String> =
        query_scalar("SELECT doc_key FROM knowledge WHERE project_id=$1 AND archived=$2")
            .bind(p)
            .bind(i64::from(kind == "archive"))
            .fetch_all(&mut **tx)
            .await?;
    keys.retain(|k| access.can(k, Level::Read));
    if kind == "root" {
        let parents: Vec<(String, String)> =
            query_as("SELECT parent,child FROM knowledge_edges WHERE project_id=$1 AND active=1")
                .bind(p)
                .fetch_all(&mut **tx)
                .await?;
        let nested: BTreeSet<_> = parents
            .into_iter()
            .filter_map(|(a, b)| access.can(&a, Level::Read).then_some(b))
            .collect();
        keys.retain(|k| !nested.contains(k));
    }
    keys.sort_unstable();
    let total = keys.len();
    let selected: Vec<_> = keys.iter().skip(start).take(n).collect();
    let mut items = vec![];
    if !selected.is_empty() {
        let graph = Graph::adjacent(tx, p, &selected).await?;
        let sql = format!(
            "SELECT doc_key,title,version,summary,tags,updated_ms FROM knowledge
            WHERE project_id=$1 AND doc_key IN ({})",
            params(selected.len())
        );
        // Only numbered slots from params() vary with the page size.
        let mut q =
            query_as::<_, (String, String, i64, String, String, i64)>(sqlx::AssertSqlSafe(sql))
                .bind(p);
        for key in selected {
            q = q.bind(key);
        }
        let mut rows = q.fetch_all(&mut **tx).await?;
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        for (key, title, version, summary, tags, updated_ms) in rows {
            let children = graph
                .children(&key)
                .filter(|k| access.can(k, Level::Read))
                .count();
            items.push(ListEntry {
                key,
                title,
                version,
                summary: (!summary.is_empty()).then_some(summary),
                tags: serde_json::from_str(&tags)?,
                child_count: children,
                updated_at_ms: updated_ms,
            });
        }
    }
    Ok(Listing {
        records: items,
        total,
        next_cursor: next(&tag, start + n, total)?,
    })
}

struct DocumentRow {
    key: String,
    title: String,
    version: i64,
    summary: String,
    tags: String,
    bytes: i64,
    lines: i64,
    created: i64,
    updated: i64,
    outline: String,
    body: String,
}
/// Read up to 32,768 Unicode scalars. The offset may equal the length
/// (empty last page). Larger offsets fail with invalid_offset.
///
/// ```
/// let page = fourdt_core::knowledge::text_page("Я界🚀", 1)?;
/// assert_eq!(page.content, "界🚀");
/// assert_eq!(page.next_char, None);
/// # Ok::<(), fourdt_core::Error>(())
/// ```
pub fn text_page(body: &str, offset: usize) -> Result<TextPage> {
    let mut chars = body.chars();
    ensure!(
        offset == 0 || chars.nth(offset - 1).is_some(),
        "invalid_offset"
    );
    let content = chars.by_ref().take(32768).collect();
    Ok(TextPage {
        content,
        char_offset: offset,
        next_char: chars.next().map(|_| offset + 32768),
    })
}

fn outline_page(raw: &str, offset: usize, total_lines: i64) -> Result<Outline> {
    let all: Vec<markdown::Heading> = serde_json::from_str(raw)?;
    let total = all.len();
    ensure!(offset <= total, "invalid_offset");
    let mut headings = vec![];
    let mut size = 0;
    for h in all.into_iter().skip(offset).take(512) {
        let mut title = h.title;
        let title_truncated = title.len() > 8192;
        if title_truncated {
            title = title.chars().take(2048).collect();
        }
        let item = Heading {
            title,
            level: h.level,
            start_line: h.start_line,
            end_line: h.end_line,
            title_truncated,
        };
        size += serde_json::to_vec(&item)?.len() + 1;
        if size > 262144 {
            break;
        }
        headings.push(item);
    }
    let end = offset + headings.len();
    Ok(Outline {
        next_heading: (end < total).then_some(end),
        headings,
        total_lines,
    })
}

fn render(row: DocumentRow, req: &Read, graph: &Graph, access: &Access) -> Result<DocumentView> {
    let DocumentRow {
        key,
        title,
        version,
        summary,
        tags,
        bytes,
        lines,
        created,
        updated,
        outline,
        body,
    } = row;
    if let Some(
        Body::Text { version: v, .. }
        | Body::Headings { version: v, .. }
        | Body::Selection { version: v, .. },
    ) = &req.body
    {
        crate::error::expect_version(crate::error::VersionTarget::Document, version, *v)?;
    }
    Ok(match &req.body {
        None | Some(Body::Mode(Mode::Metadata)) => {
            let visible = |k: &&String| access.can(k, Level::Read);
            let mut parents = graph.parents(&key).filter(visible);
            let mut children = graph.children(&key).filter(visible);
            let parent_keys: Vec<_> = parents.by_ref().take(10).cloned().collect();
            let child_keys: Vec<_> = children.by_ref().take(10).cloned().collect();
            let mut actions = vec![Action::Read, Action::Activity];
            if access.can(&key, Level::Write) {
                actions.push(Action::Update)
            }
            if access.can(&key, Level::Manage) {
                actions.extend([Action::Link, Action::Archive])
            }
            DocumentView::Metadata(Metadata {
                title,
                summary: (!summary.is_empty()).then_some(summary),
                tags: serde_json::from_str(&tags)?,
                body_bytes: bytes,
                total_lines: lines,
                created_at_ms: created,
                updated_at_ms: updated,
                parent_count: parent_keys.len() + parents.count(),
                child_count: child_keys.len() + children.count(),
                parents: parent_keys,
                children: child_keys,
                actions,
            })
        }
        Some(Body::Mode(Mode::Version)) => DocumentView::Version {},
        Some(Body::Mode(Mode::Full)) => DocumentView::Full {
            body: FullText {
                content: body,
                total_lines: lines,
            },
        },
        Some(Body::Mode(Mode::Outline)) => DocumentView::Outline(outline_page(&outline, 0, lines)?),
        Some(Body::Text { offset, .. }) => DocumentView::Text {
            body: text_page(&body, *offset)?,
        },
        Some(Body::Headings { offset, .. }) => {
            DocumentView::Outline(outline_page(&outline, *offset, lines)?)
        }
        Some(Body::Selection { sections, .. }) => {
            let h: Vec<markdown::Heading> = serde_json::from_str(&outline)?;
            DocumentView::Sections {
                sections: markdown::sections(&body, &h, sections)?,
            }
        }
    })
}

async fn load_records(
    tx: &mut Tx<'_>,
    p: &str,
    requests: &[Read],
    access: &Access,
) -> Result<Vec<DocumentRow>> {
    use sqlx::Row;
    let mut expanded = vec![];
    let mut outlines = vec![];
    for (idx, r) in requests.iter().enumerate() {
        if matches!(
            r.body,
            Some(Body::Text { .. } | Body::Selection { .. } | Body::Mode(Mode::Full))
        ) {
            expanded.push(format!("${}", idx + 2));
        }
        if matches!(
            r.body,
            Some(Body::Headings { .. } | Body::Selection { .. } | Body::Mode(Mode::Outline))
        ) {
            outlines.push(format!("${}", idx + 2));
        }
    }
    let column = |name: &str, list: Vec<String>| {
        if list.is_empty() {
            "CAST('' AS TEXT)".into()
        } else {
            format!(
                "CASE WHEN doc_key IN ({}) THEN {name} ELSE '' END",
                list.join(",")
            )
        }
    };
    let sql = format!(
            "SELECT doc_key,title,version,summary,tags,body_bytes,lines,created_ms,updated_ms,{} AS outline,{} AS body
             FROM knowledge WHERE project_id=$1 AND archived=0 AND doc_key IN ({})",
            column("outline", outlines),
            column("body", expanded),
            params(requests.len())
        );
    // Only the literal outline/body columns and numbered key slots enter SQL.
    let mut q = query(sqlx::AssertSqlSafe(sql)).bind(p);
    for req in requests {
        let key = &req.key;
        q = q.bind(if access.can(key, Level::Read) {
            key.as_str()
        } else {
            ""
        });
    }

    let mut records = Vec::new();
    for row in q.fetch_all(&mut **tx).await? {
        records.push(DocumentRow {
            key: row.try_get("doc_key")?,
            title: row.try_get("title")?,
            version: row.try_get("version")?,
            summary: row.try_get("summary")?,
            tags: row.try_get("tags")?,
            bytes: row.try_get("body_bytes")?,
            lines: row.try_get("lines")?,
            created: row.try_get("created_ms")?,
            updated: row.try_get("updated_ms")?,
            outline: row.try_get("outline")?,
            body: row.try_get("body")?,
        });
    }
    Ok(records)
}

fn relations<T>(items: Vec<T>, (start, n, tag): (usize, usize, String)) -> Result<Relations<T>> {
    let total = items.len();
    Ok(Relations {
        items: items.into_iter().skip(start).take(n).collect(),
        total,
        next_cursor: next(&tag, start + n, total)?,
    })
}

async fn related_view(
    tx: &mut Tx<'_>,
    p: &str,
    graph: &Graph,
    access: &Access,
    key: &str,
    view: View,
    pagination: (usize, usize, String),
) -> Result<DocumentView> {
    if matches!(view, View::References) {
        let refs: Vec<(i64, String)> = query_as(
            "SELECT item,relation_id FROM links
                             WHERE project_id=$1 AND doc_key=$2 AND active=1 ORDER BY item",
        )
        .bind(p)
        .bind(key)
        .fetch_all(&mut **tx)
        .await?;
        return Ok(DocumentView::References(relations(
            refs.into_iter()
                .map(|(item, relation_id)| Reference { item, relation_id })
                .collect(),
            pagination,
        )?));
    }
    let neighbors = graph
        .edges
        .iter()
        .filter_map(|((a, b), v)| {
            let other = match view {
                View::Parents if b == key => a,
                View::Children if a == key => b,
                _ => return None,
            };
            access.can(other, Level::Read).then(|| Neighbor {
                key: other.clone(),
                version: *v,
            })
        })
        .collect();
    let page = relations(neighbors, pagination)?;
    Ok(if matches!(view, View::Parents) {
        DocumentView::Parents(page)
    } else {
        DocumentView::Children(page)
    })
}

async fn read_batch(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    access: &Access,
    requests: Vec<Read>,
) -> Result<ReadResult> {
    let p = scope.project_id();
    let keys: Vec<_> = requests.iter().map(|r| &r.key).collect();
    check_batch(&keys)?;
    ensure!(keys.iter().all(|k| valid_key(k)), "invalid_key");
    let related: Vec<_> = requests
        .iter()
        .filter(|r| {
            access.can(&r.key, Level::Read)
                && !matches!(r.view, Some(View::References))
                && matches!(r.body, None | Some(Body::Mode(Mode::Metadata)))
        })
        .map(|r| &r.key)
        .collect();
    let graph = Graph::adjacent(tx, p, &related).await?;

    let mut rows = load_records(tx, p, &requests, access).await?;
    let mut records = Vec::with_capacity(requests.len());
    let mut size = 0;
    for req in requests {
        let key = &req.key;
        let Some(index) = rows.iter().position(|r| r.key == *key) else {
            records.push(ReadRow {
                key: req.key,
                outcome: Outcome::Failed {
                    error: ReadError::ResourceUnavailable,
                },
            });
            continue;
        };
        let row = rows.swap_remove(index);
        let version = row.version;
        let total_lines = row.lines;
        let outcome = if let Some(view) = req.view {
            ensure!(req.body.is_none(), "view_and_body");
            let pagination = match page(
                tx,
                scope,
                access,
                ("relations", key, view),
                req.after.as_deref(),
                req.limit,
            )
            .await
            {
                Ok(data) => data,
                Err(e) => {
                    let error = match e.code() {
                        "invalid_cursor" => ReadError::InvalidCursor,
                        "invalid_limit" => ReadError::InvalidLimit,
                        _ => return Err(e),
                    };
                    records.push(ReadRow {
                        key: req.key,
                        outcome: Outcome::Failed { error },
                    });
                    continue;
                }
            };
            Outcome::Found {
                version,
                view: related_view(tx, p, &graph, access, key, view, pagination).await?,
            }
        } else {
            ensure!(
                req.limit.is_none() && req.after.is_none(),
                "pagination_requires_view"
            );
            match render(row, &req, &graph, access) {
                Ok(view) => Outcome::Found { version, view },
                Err(e) => {
                    let error = match e.code() {
                        "version_conflict" => SelectionError::VersionConflict,
                        "invalid_offset" => SelectionError::InvalidOffset,
                        "invalid_sections" => SelectionError::InvalidSections,
                        "heading_not_found" => SelectionError::HeadingNotFound,
                        "ambiguous_heading" => SelectionError::AmbiguousHeading,
                        "body_range_out_of_bounds" => SelectionError::BodyRangeOutOfBounds,
                        _ => return Err(e),
                    };
                    Outcome::Rejected {
                        error,
                        version,
                        total_lines,
                    }
                }
            }
        };
        let result = ReadRow {
            key: req.key,
            outcome,
        };
        size += serde_json::to_vec(&result)?.len();
        ensure!(size <= 524288, "response_too_large");
        records.push(result);
    }
    Ok(ReadResult::Batch { records })
}

impl Engine {
    /// Read roots (default), catalog or 1–10 distinct keys in one authorized snapshot.
    /// Invalid batches, list cursors, storage errors and oversize responses fail the call.
    /// Inspect each [Outcome] for independent visibility and selector failures.
    ///
    /// ```
    /// use fourdt_core::{Engine, knowledge::{ReadRequest, ReadResult}};
    /// async fn count(engine: &Engine) -> fourdt_core::Result<usize> {
    ///     let ReadResult::Root(page) = engine.knowledge_read(ReadRequest::default()).await?
    ///         else { unreachable!() };
    ///     Ok(page.total)
    /// }
    /// ```
    pub async fn knowledge_read(&self, request: ReadRequest) -> Result<ReadResult> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let data = match request.records {
            Some(requests) => {
                ensure!(
                    request.view.is_none() && request.after.is_none() && request.limit.is_none(),
                    "invalid_batch"
                );
                read_batch(&mut tx, &self.scope, &access, requests).await?
            }
            None => {
                let view = request.view.unwrap_or_default();
                let kind = match view {
                    List::Root => "root",
                    List::Catalog => "catalog",
                };
                let entries = listing(
                    &mut tx,
                    &self.scope,
                    &access,
                    kind,
                    request.limit,
                    request.after.as_deref(),
                )
                .await?;
                match view {
                    List::Root => ReadResult::Root(entries),
                    List::Catalog => ReadResult::Catalog(entries),
                }
            }
        };
        tx.commit().await?;
        Ok(data)
    }

    /// List visible archived documents. Restart from None after a cursor conflict.
    pub async fn archive_list(&self, limit: Option<usize>, after: Option<&str>) -> Result<Listing> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let data = listing(&mut tx, &self.scope, &access, "archive", limit, after).await?;
        tx.commit().await?;
        Ok(data)
    }
    /// Open an immutable text revision under current read grants. Pass the binding's
    /// text version. Hidden, missing and transition-only revisions are unavailable.
    pub async fn knowledge_revision(&self, key: &str, v: i64) -> Result<Revision> {
        let mut tx = self.begin(Permission::Read).await?;
        self.visibility(&mut tx).await?.need(key, Level::Read)?;
        let p = self.scope.project_id();
        let record = revision(&mut tx, p, key, v).await?;
        let (actor,at,action,reason):(String,i64,String,String)=query_as(
            "SELECT actor_id,at_ms,action,reason FROM knowledge_events e JOIN knowledge_revisions r USING(project_id,doc_key,event_id) WHERE project_id=$1 AND doc_key=$2 AND r.version=$3")
            .bind(p).bind(key).bind(v).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        use serde::de::value::{Error, StrDeserializer};
        let action = RevisionAction::deserialize(StrDeserializer::<Error>::new(&action))?;
        Ok(Revision {
            version: v,
            record,
            actor_id: actor,
            at_ms: at,
            action,
            reason,
        })
    }
    /// Newest visible events first. A hidden parent hides its entire edge event
    /// before pagination. Changing grants or data invalidates the cursor.
    pub async fn knowledge_history(
        &self,
        key: &str,
        limit: Option<usize>,
        after: Option<&str>,
    ) -> Result<Page<Event>> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        access.need(key, Level::Read)?;
        let (start, n, tag) =
            page(&mut tx, &self.scope, &access, ("events", key), after, limit).await?;
        type EventRow = (i64, i64, String, i64, String, String, String, String);
        use futures_util::TryStreamExt;
        // Grants are applied before the visible offset. Local owners can page in SQL.
        let all = matches!(access, Access::All);
        macro_rules! events {
            ($suffix:literal) => {
                concat!(
                    "SELECT seq,version,actor_id,at_ms,action,reason,details,event_id
                     FROM knowledge_events WHERE project_id=$1 AND doc_key=$2 ORDER BY seq DESC",
                    $suffix
                )
            };
        }
        let sql = if all {
            events!(" LIMIT $3 OFFSET $4")
        } else {
            events!("")
        };
        let mut q = query_as::<_, EventRow>(sql)
            .bind(self.scope.project_id())
            .bind(key);
        if all {
            q = q.bind(n as i64 + 1).bind(start as i64);
        }
        let mut rows = q.fetch(&mut *tx);
        let mut items = Vec::new();
        let mut skip = if all { 0 } else { start };
        while let Some((seq, v, actor, at, action, reason, raw, event_id)) = rows.try_next().await?
        {
            let action = EventAction::load(&action, &raw)?;
            if let EventAction::Linked(edge) | EventAction::Unlinked(edge) = &action
                && !access.can(&edge.parent_key, Level::Read)
            {
                continue;
            }
            if skip > 0 {
                skip -= 1;
                continue;
            }
            items.push(Event {
                id: seq,
                event_id,
                version: v,
                actor_id: actor,
                at_ms: at,
                action,
                reason,
            });
            if items.len() > n {
                break;
            }
        }
        drop(rows);
        ensure!(!items.is_empty(), "resource_unavailable");
        tx.commit().await?;
        let cursor = next(&tag, start + n, start + items.len())?;
        items.truncate(n);
        Ok(Page {
            items,
            next_cursor: cursor,
        })
    }
}

impl Engine {
    /// Active graph in one read snapshot. Each visible node appears once,
    /// with all visible parents, even when several paths lead to it.
    pub async fn knowledge_tree(&self) -> Result<Tree> {
        let mut tx = self.begin(Permission::Read).await?;
        let access = self.visibility(&mut tx).await?;
        let project = self.scope.project_id();
        let graph = Graph::load(&mut tx, project).await?;
        let mut nodes: Vec<(String, String, i64)> = query_as(
            "SELECT doc_key,title,version FROM knowledge WHERE project_id=$1 AND archived=0",
        )
        .bind(project)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        nodes.sort_by(|a, b| a.0.cmp(&b.0));
        let records: Vec<_> = nodes
            .into_iter()
            .filter(|(key, _, _)| access.can(key, Level::Read))
            .map(|(key, title, version)| {
                let parents: Vec<_> = graph
                    .parents(&key)
                    .filter(|p| access.can(p, Level::Read))
                    .cloned()
                    .collect();
                Node {
                    key,
                    title,
                    version,
                    parents,
                }
            })
            .collect();
        Ok(Tree { records })
    }
}
