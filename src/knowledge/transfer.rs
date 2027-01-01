//! File-format boundary. The CLI owns paths. Import rechecks the plan under the project lock.
use super::*;
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use std::io::{Read as IoRead, Write};
const FORMAT: &str = "4dreamteam.knowledge-transfer/v1";
const RAW: usize = 50 * 1024 * 1024;
const GZ: usize = 10 * 1024 * 1024;

#[derive(JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    project: String,
    root_key: Option<String>,
    include_descendants: bool,
}
#[derive(JsonSchema, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(doc, doc = "Directed link between transferred documents.")]
pub struct Edge {
    #[cfg_attr(doc, doc = "Source parent key.")]
    pub parent_key: String,
    #[cfg_attr(doc, doc = "Source child key.")]
    pub child_key: String,
}
#[derive(JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Portable snapshot of document content and links without history. Construct by export or decode."
)]
pub struct Bundle {
    schema: String,
    exported_at: String,
    source: Source,
    records: Vec<Record>,
    links: Vec<Edge>,
}

fn limited(reader: impl IoRead, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    reader.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "bundle_too_large");
    Ok(bytes)
}
impl Bundle {
    /// Source edges counted by [Plan::links], before conflict resolutions.
    pub fn links(&self) -> &[Edge] {
        &self.links
    }
    /// Source documents in key order, without revision history.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    #[cfg_attr(
        doc,
        doc = "Read and validate a plain or gzip bundle with size limits of 50 MiB raw and 10 MiB compressed."
    )]
    pub fn decode(mut reader: impl IoRead) -> Result<Self> {
        let head = limited((&mut reader).take(2), 2)?;
        let gzip = head == [31, 139];
        let reader = head.as_slice().chain(reader);
        let bytes = if gzip {
            let data = limited(reader, GZ)?;
            limited(MultiGzDecoder::new(&data[..]), RAW)?
        } else {
            limited(reader, RAW)?
        };
        let mut bundle: Bundle = crate::input::parse(crate::input::json(&bytes)?)?;
        ensure!(bundle.schema == FORMAT, "unsupported_bundle_version");
        ensure!(
            bundle.records.len() <= 5000 && bundle.links.len() <= 20000,
            "bundle_too_large"
        );
        for r in &mut bundle.records {
            r.normalize()?;
        }
        bundle.records.sort_by(|a, b| a.key.cmp(&b.key));
        bundle.links.sort();
        ensure!(
            bundle.records.windows(2).all(|w| w[0].key != w[1].key),
            "duplicate_bundle_key"
        );
        ensure!(
            bundle.links.windows(2).all(|w| w[0] != w[1]),
            "duplicate_bundle_link"
        );
        let mut incoming: BTreeMap<_, usize> =
            bundle.records.iter().map(|r| (r.key.as_str(), 0)).collect();
        let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for link in &bundle.links {
            ensure!(
                incoming.contains_key(link.parent_key.as_str()),
                "invalid_bundle_link"
            );
            *incoming
                .get_mut(link.child_key.as_str())
                .ok_or_else(|| crate::Error::from_code("invalid_bundle_link"))? += 1;
            children
                .entry(&link.parent_key)
                .or_default()
                .push(&link.child_key);
        }
        let mut roots: Vec<_> = incoming
            .iter()
            .filter_map(|(k, n)| (*n == 0).then_some(*k))
            .collect();
        let mut seen = 0;
        while let Some(parent) = roots.pop() {
            seen += 1;
            for &child in children.get(parent).into_iter().flatten() {
                let n = incoming.get_mut(child).expect("validated child");
                *n -= 1;
                if *n == 0 {
                    roots.push(child)
                }
            }
        }
        ensure!(seen == bundle.records.len(), "cyclic_bundle");
        Ok(bundle)
    }
    #[cfg_attr(doc, doc = "Encode the validated transfer, optionally with gzip.")]
    pub fn encode(&self, gzip: bool) -> Result<Vec<u8>> {
        let raw = serde_json::to_vec(self)?;
        ensure!(raw.len() <= RAW, "bundle_too_large");
        if !gzip {
            return Ok(raw);
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&raw)?;
        let compressed = encoder.finish()?;
        ensure!(compressed.len() <= GZ, "bundle_too_large");
        Ok(compressed)
    }
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(
    doc,
    doc = "Decision for one conflicting source key. Choose only an action permitted by the preview."
)]
pub enum Resolution {
    #[cfg_attr(doc, doc = "Replace target content at the matching location.")]
    Overwrite,
    #[cfg_attr(doc, doc = "Leave the target unchanged.")]
    Skip,
    #[cfg_attr(doc, doc = "Use the automatically suggested free key.")]
    AutoSuffix,
    #[cfg_attr(doc, doc = "Import under an explicit free key.")]
    Rename {
        #[cfg_attr(doc, doc = "New document key.")]
        key: String,
    },
}

/// CLI conflict file. Each source key has exactly one named decision.
pub fn resolutions(bytes: &[u8]) -> Result<BTreeMap<String, Resolution>> {
    let input = crate::input::json(bytes)?;
    let entries = serde_json::from_value::<BTreeMap<String, Value>>(input)
        .map_err(|_| crate::Error::from_code("invalid_resolution"))?;
    entries
        .into_iter()
        .map(|(key, value)| {
            ensure!(valid_key(&key), "invalid_key");
            Ok((key, crate::input::parse(value)?))
        })
        .collect()
}

#[derive(Serialize)]
/// Reviewed import request. A stale plan requires a new preview.
pub struct Import {
    /// Original preview input.
    pub bundle: Bundle,
    /// Same destination parent as preview, absent for project root.
    pub parent: Option<String>,
    /// Opaque hash returned by preview.
    pub plan_hash: String,
    /// One decision per conflicting source key.
    pub resolutions: BTreeMap<String, Resolution>,
}

/// Why a source key cannot be imported automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Key reserved by archived content.
    Archived,
    /// Existing document at the requested location.
    SameLocation,
    /// Existing key under different parents.
    DifferentLocation,
}

/// Content differences independent of location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangedField {
    /// Display title differs.
    Title,
    /// Optional summary differs.
    Summary,
    /// Markdown differs.
    Body,
    /// Document labels differ.
    Tags,
}

/// Choices for a conflict. [Resolution::Rename] also requires a target key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AllowedAction {
    /// Supply a different key.
    Rename,
    /// Use the automatically suggested free key.
    AutoSuffix,
    /// Leave the target unchanged.
    Skip,
    /// Replace target content at the matching location.
    Overwrite,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// A source document requiring a decision before import.
pub struct Conflict {
    /// Original key in the bundle.
    pub source_key: String,
    /// Reason automatic import cannot proceed.
    pub kind: ConflictKind,
    /// Current local document version, including archive transitions.
    pub existing_version: i64,
    /// Differences in content independent of parent links.
    pub changed_fields: Vec<ChangedField>,
    /// Free at preview time, used by auto_suffix.
    pub suggested_key: String,
    /// Permitted decisions for this conflict.
    pub allowed_actions: Vec<AllowedAction>,
}

/// Read-only import classification. Apply resolves conflicts and rechecks the plan.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Opaque. Keep the exact bundle and destination parent with this value.
    pub plan_hash: String,
    /// Number of source records.
    pub records: usize,
    /// Number of source edges, available through [Bundle::links].
    pub links: usize,
    /// New document keys.
    pub creates: Vec<String>,
    /// Identical records needing no new version.
    pub unchanged: Vec<String>,
    /// Keys requiring explicit resolutions.
    pub conflicts: Vec<Conflict>,
}

fn suffixed(key: &str, i: i32) -> String {
    let tail = format!("-{i}");
    format!(
        "{}{tail}",
        key[..key.len().min(80 - tail.len())].trim_end_matches('-')
    )
}

fn suffix(key: &str, occupied: &mut BTreeSet<String>) -> String {
    for i in 2.. {
        let candidate = suffixed(key, i);
        if occupied.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}
async fn preview(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    bundle: &Bundle,
    parent: Option<&str>,
) -> Result<Plan> {
    let p = scope.project_id();
    if let Some(key) = parent {
        require_active(tx, p, key).await?;
    }
    let generation: i64 = query_scalar("SELECT generation FROM projects WHERE project_id=$1")
        .bind(p)
        .fetch_one(&mut **tx)
        .await?;
    let graph = Graph::load(tx, p).await?;
    let existing: BTreeSet<String> =
        query_scalar("SELECT doc_key FROM knowledge WHERE project_id=$1")
            .bind(p)
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .collect();
    let mut occupied = existing.clone();
    occupied.extend(bundle.records.iter().map(|r| r.key.clone()));
    let mut plan = Plan {
        plan_hash: digest(&(p, scope.actor_id(), generation, bundle, parent))?,
        records: bundle.records.len(),
        links: bundle.links.len(),
        creates: vec![],
        unchanged: vec![],
        conflicts: vec![],
    };
    let mut parents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for e in &bundle.links {
        parents
            .entry(&e.child_key)
            .or_default()
            .insert(&e.parent_key);
    }
    for r in &bundle.records {
        let k = &r.key;
        if !existing.contains(k) {
            plan.creates.push(k.clone());
            continue;
        }
        let (old, v, archived) = load(tx, p, k).await?;
        let expected = parents
            .get(k.as_str())
            .cloned()
            .unwrap_or_else(|| parent.into_iter().collect());
        let actual: BTreeSet<_> = graph.parents(k).map(String::as_str).collect();
        let same = if expected.is_empty() {
            actual.is_empty()
        } else {
            expected.is_subset(&actual)
        };
        if !archived && same && old == *r {
            plan.unchanged.push(k.clone());
            continue;
        }
        let kind = if archived {
            ConflictKind::Archived
        } else if same {
            ConflictKind::SameLocation
        } else {
            ConflictKind::DifferentLocation
        };
        let mut actions = vec![
            AllowedAction::Rename,
            AllowedAction::AutoSuffix,
            AllowedAction::Skip,
        ];
        if kind == ConflictKind::SameLocation {
            actions.push(AllowedAction::Overwrite);
        }
        let changed_fields = [
            (ChangedField::Title, old.title != r.title),
            (ChangedField::Summary, old.summary != r.summary),
            (ChangedField::Body, old.body != r.body),
            (ChangedField::Tags, old.tags != r.tags),
        ]
        .into_iter()
        .filter_map(|(s, b)| b.then_some(s))
        .collect();
        plan.conflicts.push(Conflict {
            source_key: k.clone(),
            kind,
            existing_version: v,
            changed_fields,
            suggested_key: suffix(k, &mut occupied),
            allowed_actions: actions,
        });
    }
    Ok(plan)
}

impl Import {
    // Existing keys and edges at preview time cannot be reconstructed on retry.
    // Explicit resolutions and the source graph still constrain the answer.
    pub(crate) fn matches_result(&self, result: &crate::ImportChange) -> bool {
        let mut targets = BTreeSet::new();
        let mut updated = 0;
        let mut renamed = 0;
        for record in &self.bundle.records {
            let source = &record.key;
            let target = result.keys.get(source);
            let decision = self.resolutions.get(source);
            if matches!(decision, Some(Resolution::Skip)) {
                if target.is_some() {
                    return false;
                }
                continue;
            }
            let Some(target) = target else { return false };
            if !targets.insert(target) {
                return false;
            }
            let valid = match decision {
                Some(Resolution::Rename { key }) => {
                    renamed += 1;
                    target == key
                }
                Some(Resolution::AutoSuffix) => {
                    renamed += 1;
                    target
                        .rsplit_once('-')
                        .and_then(|(_, n)| n.parse().ok())
                        .is_some_and(|n| n >= 2 && *target == suffixed(source, n))
                }
                _ => {
                    updated += usize::from(decision.is_some());
                    target == source
                }
            };
            if !valid {
                return false;
            }
        }
        let edges = self
            .bundle
            .links
            .iter()
            .filter(|e| {
                result.keys.contains_key(&e.parent_key) && result.keys.contains_key(&e.child_key)
            })
            .count();
        targets.len() == result.keys.len()
            && result.updated == updated
            && result.created >= renamed
            && result.links_created
                <= edges
                    + if self.parent.is_some() {
                        result.created
                    } else {
                        0
                    }
            && (self.parent.is_none() || result.links_created >= result.created)
    }
}

pub(super) async fn apply(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    request: Import,
    effects: &mut Effects,
) -> Result<crate::ImportChange> {
    let Import {
        bundle,
        parent,
        plan_hash,
        mut resolutions,
    } = request;
    let plan = preview(tx, scope, &bundle, parent.as_deref()).await?;
    ensure!(plan.plan_hash == plan_hash, "stale_plan");
    let mut mapped: BTreeMap<_, _> = bundle
        .records
        .iter()
        .map(|r| (r.key.clone(), r.key.clone()))
        .collect();
    let mut overwrite = BTreeMap::new();
    let mut skipped = 0;
    for c in plan.conflicts {
        let k = c.source_key;
        match resolutions
            .remove(&k)
            .ok_or_else(|| crate::Error::from_code("resolution_required"))?
        {
            Resolution::Skip => {
                skipped += 1;
                mapped.remove(&k);
            }
            Resolution::Rename { key } => {
                ensure!(valid_key(&key), "invalid_key");
                mapped.insert(k, key);
            }
            Resolution::AutoSuffix => {
                mapped.insert(k, c.suggested_key);
            }
            Resolution::Overwrite => {
                ensure!(c.kind == ConflictKind::SameLocation, "invalid_resolution");
                overwrite.insert(k, c.existing_version);
            }
        }
    }
    ensure!(resolutions.is_empty(), "unexpected_resolution");
    ensure!(
        mapped.values().collect::<BTreeSet<_>>().len() == mapped.len(),
        "duplicate_target"
    );
    let mut created = 0;
    let mut updated = 0;
    let mut new_keys = BTreeSet::new();
    let unchanged: BTreeSet<_> = plan.unchanged.into_iter().collect();
    for mut record in bundle.records {
        let Some(target) = mapped.get(&record.key) else {
            continue;
        };
        if unchanged.contains(&record.key) {
            continue;
        }
        if let Some(v) = overwrite.get(&record.key) {
            save(tx, scope, &record, v + 1, "updated", "import", Value::Null).await?;
            updated += 1;
        } else {
            record.key = target.clone();
            effects
                .created
                .push(save(tx, scope, &record, 1, "created", "import", Value::Null).await?);
            new_keys.insert(target.clone());
            created += 1;
        }
    }
    let mut pairs = BTreeSet::new();
    let mut attached = BTreeSet::new();
    for link in bundle.links {
        if let (Some(a), Some(b)) = (mapped.get(&link.parent_key), mapped.get(&link.child_key)) {
            attached.insert(b.clone());
            pairs.insert((a.clone(), b.clone()));
        }
    }
    if let Some(target) = parent {
        for child in new_keys.difference(&attached) {
            pairs.insert((target.clone(), child.clone()));
        }
    }
    let mut graph = Graph::load(tx, scope.project_id()).await?;
    let mut links = 0;
    for (a, b) in pairs {
        if graph.edges.contains_key(&(a.clone(), b.clone())) {
            continue;
        }
        ensure!(!graph.descendants(&b, false).contains(&a), "cycle");
        let v = graph::edge(tx, scope, &a, &b, true, 0).await?;
        effects.edge(&a, &b, true);
        graph.insert(&a, &b, v);
        links += 1;
    }
    Ok(crate::ImportChange {
        created,
        updated,
        unchanged: unchanged.len(),
        skipped,
        links_created: links,
        keys: mapped,
    })
}

impl Engine {
    /// Export active documents with unrestricted read access. None selects all, otherwise choose a root and optionally its descendants.
    pub async fn export(&self, root: Option<String>, descendants: bool) -> Result<Bundle> {
        let mut tx = self.begin(Permission::Read).await?;
        self.visibility(&mut tx).await?.unrestricted()?;
        let p = self.scope.project_id();
        let graph = Graph::load(&mut tx, p).await?;
        let keys: BTreeSet<_> = if let Some(k) = &root {
            require_active(&mut tx, p, k).await?;
            if descendants {
                graph.descendants(k, false)
            } else {
                BTreeSet::from([k.clone()])
            }
        } else {
            query_scalar(
                "SELECT doc_key FROM knowledge WHERE project_id=$1 AND archived=0 LIMIT 5001",
            )
            .bind(p)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect()
        };
        ensure!(keys.len() <= 5000, "bundle_too_large");
        let mut records = vec![];
        let mut size = 0;
        for key in &keys {
            let (record, _, _) = load(&mut tx, p, key).await?;
            size += serde_json::to_vec(&record)?.len();
            ensure!(size <= RAW, "bundle_too_large");
            records.push(record);
        }
        let links: Vec<_> = graph
            .edges
            .into_keys()
            .filter(|(a, b)| keys.contains(a) && keys.contains(b))
            .map(|(parent_key, child_key)| Edge {
                parent_key,
                child_key,
            })
            .collect();
        ensure!(links.len() <= 20000, "bundle_too_large");
        tx.commit().await?;
        Ok(Bundle {
            schema: FORMAT.into(),
            exported_at: export_time(jiff::Timestamp::now()),
            source: Source {
                project: p.into(),
                root_key: root,
                include_descendants: descendants,
            },
            records,
            links,
        })
    }
    /// Inspect a transfer with unrestricted Knowledge read access. An optional parent
    /// must be active. Preview does not grant permission to apply or reserve keys.
    pub async fn import_preview(&self, bundle: &Bundle, parent: Option<&str>) -> Result<Plan> {
        let mut tx = self.begin(Permission::Read).await?;
        self.visibility(&mut tx).await?.unrestricted()?;
        let plan = preview(&mut tx, &self.scope, bundle, parent).await?;
        tx.commit().await?;
        Ok(plan)
    }
}

// The exact text, including fractional precision and UTC suffix, enters planHash.
fn export_time(timestamp: jiff::Timestamp) -> String {
    let utc = jiff::tz::Offset::UTC.to_datetime(timestamp);
    let precision = match utc.subsec_nanosecond() {
        0 => 0,
        n if n % 1_000_000 == 0 => 3,
        n if n % 1_000 == 0 => 6,
        _ => 9,
    };
    format!("{utc:.precision$}+00:00")
}

#[test]
fn export_time_precision() {
    for (seconds, nanos, expected) in [
        (0, 0, "1970-01-01T00:00:00+00:00"),
        (0, 120_000_000, "1970-01-01T00:00:00.120+00:00"),
        (0, 123_400_000, "1970-01-01T00:00:00.123400+00:00"),
        (0, 123_456_789, "1970-01-01T00:00:00.123456789+00:00"),
        (86_399, 999_999_999, "1970-01-01T23:59:59.999999999+00:00"),
        (86_400, 0, "1970-01-02T00:00:00+00:00"),
    ] {
        assert_eq!(
            export_time(jiff::Timestamp::new(seconds, nanos).unwrap()),
            expected
        );
    }
}
