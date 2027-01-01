use super::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
/// Increasing levels of document access, inherited down active links.
pub enum Level {
    /// View content and history.
    Read,
    /// Edit content and create children with project permission.
    Write,
    /// Manage links and archive where project permissions allow.
    Manage,
}

/// Direct grants supplied by the trusted host. All is reserved for unrestricted projects.
#[derive(Clone, Debug, Serialize)]
pub enum Access {
    /// Unrestricted Knowledge access including transfer.
    All,
    /// Levels by key. Missing keys confer no direct rights.
    Grants(BTreeMap<String, Level>),
}

impl Access {
    /// Test this grant set without consulting storage.
    pub fn can(&self, key: &str, need: Level) -> bool {
        match self {
            Self::All => true,
            Self::Grants(map) => map.get(key).is_some_and(|v| *v >= need),
        }
    }
    /// Return resource_unavailable if the requested level is missing.
    pub fn need(&self, key: &str, level: Level) -> Result<()> {
        ensure!(self.can(key, level), "resource_unavailable");
        Ok(())
    }
    /// Require All for operations that must see the entire graph.
    pub fn unrestricted(&self) -> Result<()> {
        ensure!(matches!(self, Self::All), "permission_denied");
        Ok(())
    }
    fn inherit(&mut self, graph: &Graph) {
        if let Self::Grants(map) = self {
            let mut queue: VecDeque<_> = map.keys().cloned().collect();
            while let Some(key) = queue.pop_front() {
                let level = map[&key];
                for child in graph.children(&key) {
                    if map.get(child).is_none_or(|v| *v < level) {
                        map.insert(child.clone(), level);
                        queue.push_back(child.clone());
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Graph {
    pub edges: BTreeMap<(String, String), i64>,
    parents: BTreeMap<String, BTreeSet<String>>,
    children: BTreeMap<String, BTreeSet<String>>,
}
impl Graph {
    pub async fn load(tx: &mut Tx<'_>, p: &str) -> Result<Self> {
        let mut graph = Self::default();
        let rows: Vec<(String, String, i64)> = query_as(
            "SELECT parent,child,version FROM knowledge_edges WHERE project_id=$1 AND active=1",
        )
        .bind(p)
        .fetch_all(&mut **tx)
        .await?;
        for (parent, child, v) in rows {
            graph.insert(&parent, &child, v);
        }
        Ok(graph)
    }
    // Fetch just the parents and children of a metadata batch. Body-only reads skip the graph.
    pub async fn adjacent(tx: &mut Tx<'_>, p: &str, keys: &[&String]) -> Result<Self> {
        let mut graph = Self::default();
        if keys.is_empty() {
            return Ok(graph);
        }
        let ids = params(keys.len());
        let sql = format!(
            "SELECT parent,child,version FROM knowledge_edges WHERE project_id=$1
            AND active=1 AND (parent IN ({ids}) OR child IN ({ids}))"
        );
        // Both lists reuse the same numbered slots from params().
        let mut q = query_as::<_, (String, String, i64)>(sqlx::AssertSqlSafe(sql)).bind(p);
        for key in keys {
            q = q.bind(*key);
        }
        for (parent, child, v) in q.fetch_all(&mut **tx).await? {
            graph.insert(&parent, &child, v);
        }
        Ok(graph)
    }

    pub fn insert(&mut self, parent: &str, child: &str, v: i64) {
        self.edges.insert((parent.into(), child.into()), v);
        self.parents
            .entry(child.into())
            .or_default()
            .insert(parent.into());
        self.children
            .entry(parent.into())
            .or_default()
            .insert(child.into());
    }
    pub fn parents(&self, key: &str) -> impl Iterator<Item = &String> {
        self.parents.get(key).into_iter().flatten()
    }
    pub fn children(&self, key: &str) -> impl Iterator<Item = &String> {
        self.children.get(key).into_iter().flatten()
    }
    pub fn descendants(&self, key: &str, cascade: bool) -> BTreeSet<String> {
        let mut result = BTreeSet::from([key.to_string()]);
        let mut queue = VecDeque::from([key.to_string()]);
        while let Some(node) = queue.pop_front() {
            for child in self.children(&node) {
                if (!cascade || self.parents(child).all(|p| result.contains(p)))
                    && result.insert(child.clone())
                {
                    queue.push_back(child.clone());
                }
            }
        }
        result
    }
}

impl Engine {
    pub(crate) async fn visibility(&self, tx: &mut Tx<'_>) -> Result<Access> {
        let mut access = self.policy.knowledge(tx, &self.scope).await?;
        if matches!(&access, Access::Grants(_)) {
            access.inherit(&Graph::load(tx, self.scope.project_id()).await?);
        }
        Ok(access)
    }
}

pub(super) async fn edge(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    parent: &str,
    key: &str,
    add: bool,
    expected: i64,
) -> Result<i64> {
    let p = scope.project_id();
    let current: Option<(i64, i64)> = query_as(
        "SELECT active,version FROM knowledge_edges WHERE project_id=$1 AND parent=$2 AND child=$3",
    )
    .bind(p)
    .bind(parent)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;
    let (active, v) = current.unwrap_or((0, 0));
    let valid = if add {
        active == 0 && expected == 0
    } else {
        active == 1 && v == expected
    };
    if !valid {
        if current.is_some() {
            return Err(crate::Error::conflict(v, crate::error::VersionTarget::Edge));
        }
        bail!("version_conflict");
    }
    query("INSERT INTO knowledge_edges(project_id,parent,child,version,active) VALUES($1,$2,$3,$4,$5)
      ON CONFLICT(project_id,parent,child) DO UPDATE SET version=excluded.version, active=excluded.active")
        .bind(p).bind(parent).bind(key).bind(v+1).bind(i64::from(add)).execute(&mut **tx).await?;
    event(
        tx,
        scope,
        key,
        if add { "linked" } else { "unlinked" },
        "",
        json!({"parentKey":parent,"edgeVersion":v+1}),
    )
    .await?;
    Ok(v + 1)
}

pub(super) async fn link(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    key: &str,
    parent: &str,
    add: bool,
    expected: i64,
) -> Result<crate::LinkChange> {
    let p = scope.project_id();
    require_active(tx, p, key).await?;
    require_active(tx, p, parent).await?;
    if add {
        ensure!(
            !Graph::load(tx, p)
                .await?
                .descendants(key, false)
                .contains(parent),
            "cycle"
        );
    }
    let v = edge(tx, scope, parent, key, add, expected).await?;
    Ok(crate::LinkChange {
        key: key.into(),
        parent_key: parent.into(),
        edge_version: v,
        active: add,
    })
}

/// Effects of archiving in a single authorized snapshot.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePlan {
    /// Project version before unpinning, absent if no pins change.
    pub project_version: Option<i64>,
    /// Keys removed from important Knowledge in project order.
    pub removed_pins: Vec<String>,
    /// Affected keys and their current document versions.
    pub records: BTreeMap<String, i64>,
    /// Active links to remove as (parent, child, edge version).
    pub links: Vec<(String, String, i64)>,
    /// Opaque token for the archive command. Multiple records require explicit confirmation.
    pub token: String,
}

impl ArchivePlan {
    pub(super) async fn authorize(
        &self,
        engine: &Engine,
        tx: &mut Tx<'_>,
        checks: &mut crate::Requirements,
        preview: bool,
    ) -> Result<()> {
        for key in self.records.keys() {
            checks.need(key, Level::Manage);
        }
        for (a, b, _) in &self.links {
            checks.need(a, Level::Manage);
            checks.need(b, Level::Manage);
        }
        if self.project_version.is_some() {
            engine
                .require_permission(tx, checks, Permission::ManageProject, preview)
                .await?;
        }
        Ok(())
    }
}

pub(super) async fn plan(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    key: &str,
    expected: i64,
    access: &Access,
) -> Result<ArchivePlan> {
    let p = scope.project_id();
    access.need(key, Level::Manage)?;
    let graph = Graph::load(tx, p).await?;
    let nodes = graph.descendants(key, true);
    let mut records = BTreeMap::new();
    for k in &nodes {
        access.need(k, Level::Manage)?;
        records.insert(k.clone(), require_active(tx, p, k).await?);
    }
    crate::error::expect_version(
        crate::error::VersionTarget::Document,
        records[key],
        expected,
    )?;
    let mut links = vec![];
    for ((a, b), v) in graph.edges {
        if nodes.contains(&a) || nodes.contains(&b) {
            access.need(&a, Level::Manage)?;
            access.need(&b, Level::Manage)?;
            links.push((a, b, v));
        }
    }
    let project = crate::project::load(tx, p, None).await?;
    let removed_pins: Vec<_> = project
        .important_knowledge
        .into_iter()
        .filter(|r| records.contains_key(&r.key))
        .map(|r| r.key)
        .collect();
    let project_version = (!removed_pins.is_empty()).then_some(project.version);
    let token = digest(&(
        p,
        scope.actor_id(),
        key,
        &records,
        &links,
        project_version,
        &removed_pins,
    ))?;
    Ok(ArchivePlan {
        project_version,
        removed_pins,
        records,
        links,
        token,
    })
}

pub(crate) fn confirmed(confirm: Option<bool>, records: usize) -> bool {
    confirm == Some(true) || (confirm.is_none() && records == 1)
}

pub(super) async fn archive(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    id: &str,
    plan: ArchivePlan,
    token: &str,
    confirm: Option<bool>,
    effects: &mut Effects,
) -> Result<crate::ArchiveChange> {
    ensure!(plan.token == token, "stale_plan");
    ensure!(
        confirmed(confirm, plan.records.len()),
        "cascade_confirmation_required"
    );
    for (a, b, v) in &plan.links {
        edge(tx, scope, a, b, false, *v).await?;
        effects.edge(a, b, false);
    }
    for k in plan.records.keys() {
        let (record, v, _) = load(tx, scope.project_id(), k).await?;
        effects
            .archived
            .push(save(tx, scope, &record, v + 1, "archived", "", Value::Null).await?);
    }
    if plan.project_version.is_some() {
        crate::project::unpin(tx, scope, id, &plan.removed_pins).await?;
    }
    Ok(crate::ArchiveChange {
        archived_count: plan.records.len(),
        removed_link_count: plan.links.len(),
        project_version: plan.project_version.map(|v| v + 1),
    })
}
