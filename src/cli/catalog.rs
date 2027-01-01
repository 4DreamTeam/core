//! A leaf selects a Core request (or tagged variant), its positional key,
//! and the transport options. Both clap and schema consume these leaves.
use fourdt_core::{ProjectPatch, contracts as c, knowledge as k, work as w};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
pub enum Op {
    Init,
    Trust,
    Resume,
    Project,
    Update,
    History,
    Preview,
    Restore,
    List,
    Tree,
    Get(&'static str),
    Read,
    Create,
    Edit,
    Edge(&'static str),
    Revision(&'static str),
    Archive(&'static str),
    Export,
    Import(bool),
    Find,
    Card,
    Tasks,
    Task,
    Plan(&'static str),
    Execute(&'static str),
    Submit(&'static str),
    Activity(&'static str),
    Obstacle(&'static str),
    Blocker(&'static str),
    TaskArchive(&'static str),
    Link,
    Unlink,
    Search,
    Status,
    Doctor,
    Reindex,
    Backup,
    Verify,
    Recover,
    Mcp,
    #[cfg(feature = "web")]
    Web,
}
use Op::*;

pub struct Spec {
    pub path: &'static str,
    pub about: &'static str,
    pub op: Op,
    pub payload: Value,
    pub position: Option<&'static str>,
    pub text: Option<&'static str>,
    pub mutation: bool,
    pub version: bool,
    pub stream: bool,
    pub markdown: bool,
}

pub fn schema<T: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::default();
    settings.inline_subschemas = true;
    let mut value = json!(settings.into_generator().into_root_schema_for::<T>());
    value.as_object_mut().unwrap().remove("$schema");
    value
}
fn variant<T: JsonSchema>(tag: &str, name: &str) -> Value {
    let mut root = schema::<T>();
    let mut v = root["oneOf"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|v| v["properties"][tag]["const"] == name)
        .expect("Core action")
        .take();
    v["properties"].as_object_mut().unwrap().remove(tag);
    v["required"].as_array_mut().unwrap().retain(|s| s != tag);
    v
}
fn leaf(path: &'static str, about: &'static str, op: Op) -> Spec {
    Spec {
        path,
        about,
        op,
        payload: json!({"type":"object","properties":{},"required":[],"additionalProperties":false}),
        position: None,
        text: None,
        mutation: false,
        version: false,
        stream: false,
        markdown: false,
    }
}
impl Spec {
    fn fields(mut self, mut s: Value) -> Self {
        if s.get("required").is_none() {
            s["required"] = json!([])
        }
        self.payload = s;
        self
    }
    fn omit(mut self, name: &str) -> Self {
        self.payload["properties"]
            .as_object_mut()
            .unwrap()
            .remove(name);
        self.payload["required"]
            .as_array_mut()
            .unwrap()
            .retain(|s| s != name);
        self
    }
    fn field<T: JsonSchema>(mut self, name: &str, required: bool) -> Self {
        self.payload["properties"][name] = schema::<T>();
        if required {
            self.payload["required"]
                .as_array_mut()
                .unwrap()
                .push(json!(name))
        }
        self
    }
    fn pos(mut self, name: &'static str) -> Self {
        self.position = Some(name);
        self
    }
    fn file(mut self, name: &'static str) -> Self {
        self.text = Some(name);
        self
    }
    fn write(mut self) -> Self {
        self.mutation = true;
        self
    }
    fn version(mut self) -> Self {
        self.version = true;
        self
    }
    fn change(self) -> Self {
        self.write().version()
    }
    fn task(self) -> Self {
        self.pos("item").change()
    }
    fn page(mut self, properties: &Value) -> Self {
        for field in ["limit", "after"] {
            self.payload["properties"][field] = properties[field].clone();
        }
        self
    }
    fn markdown(mut self) -> Self {
        self.markdown = true;
        self
    }
    fn stream(mut self) -> Self {
        self.stream = true;
        self
    }
    pub fn destination(&self) -> &'static str {
        match self.op {
            Verify => "none",
            Recover | Trust => "explicit",
            Init => "explicit, environment or new local project",
            _ => "explicit, environment or trusted project",
        }
    }
    pub fn uses_path(&self) -> bool {
        matches!(self.op, Backup | Verify | Recover | Export | Import(_))
    }
    pub fn switch(&self, name: &str) -> bool {
        matches!(
            (self.op, name),
            (Export, "gzip" | "single") | (Restore, "returnArchived")
        )
    }
}
pub fn group_about(path: &str) -> &'static str {
    match path {
        "project" => "Set up a project and manage its context and history",
        "project restore" => "Preview or apply a previous project revision",
        "knowledge" => "Read, edit and connect Knowledge documents",
        "knowledge archive" => "List archived documents or preview and apply archival",
        "knowledge import" => "Preview or apply a document import",
        "work" => "Plan tasks, track progress and review results",
        "work blocker" => "Record, answer and resolve task blockers",
        "work submit" => "Submit a new or saved report for review",
        "storage" => "Inspect, maintain, back up and restore a database",
        _ => unreachable!("unknown command group {path}"),
    }
}

pub fn catalog() -> Vec<Spec> {
    // The CLI flattens the common Knowledge page into several commands.
    let page = &schema::<k::ReadRequest>()["properties"];
    let mut specs = vec![
        leaf(
            "project init",
            "Initialize here or verify an identical installation",
            Init,
        )
        .field::<String>("name", true)
        .field::<String>("brief", false)
        .file("brief"),
        leaf(
            "project trust",
            "Pin the nearest config only if it matches an explicit database",
            Trust,
        ),
        leaf(
            "project resume",
            "Read context, pins and Work summary",
            Resume,
        ),
        leaf(
            "project get",
            "Read current Project or one version with historical bindings",
            Project,
        )
        .field::<i64>("version", false),
        leaf(
            "project update",
            "Change owner settings and pins in one revision",
            Update,
        )
        .fields(schema::<ProjectPatch>())
        .field::<String>("reason", false)
        .file("userInstructions")
        .change(),
        leaf("project history", "List revisions, newest first", History)
            .field::<i64>("before", false),
        leaf(
            "project restore preview",
            "Inspect changed fields and archived pins",
            Preview,
        )
        .field::<i64>("sourceVersion", true)
        .version(),
        leaf(
            "project restore apply",
            "Restore links and settings with the preview token",
            Restore,
        )
        .fields(schema::<c::RestoreProject>())
        .omit("clientMutationId")
        .omit("expectedVersion")
        .change(),
        leaf("knowledge list", "List root or catalog pages", List)
            .field::<k::List>("view", false)
            .page(page),
        leaf("knowledge tree", "Show active nodes with all parents", Tree),
        leaf("knowledge get", "Read full Markdown", Get("full"))
            .pos("key")
            .markdown(),
        leaf(
            "knowledge outline",
            "Inspect headings. Continue via read with headingOffset",
            Get("outline"),
        )
        .pos("key"),
        leaf(
            "knowledge read",
            "Batch metadata, body, sections or edges (1–10 distinct keys)",
            Read,
        )
        .field::<Vec<k::Read>>("records", true),
        leaf(
            "knowledge create",
            "Create a document from Markdown",
            Create,
        )
        .fields(schema::<c::NewNote>())
        .omit("clientMutationId")
        .omit("key")
        .pos("key")
        .file("body")
        .write(),
        leaf(
            "knowledge update",
            "Edit metadata, body or exact replacements",
            Edit,
        )
        .fields(schema::<k::Patch>())
        .field::<String>("reason", false)
        .pos("key")
        .file("body")
        .change(),
        leaf(
            "knowledge link",
            "Add a parent with expected edge version 0",
            Edge("add"),
        )
        .pos("key")
        .field::<String>("parentKey", true)
        .change(),
        leaf(
            "knowledge unlink",
            "Remove a parent with its current edge version",
            Edge("remove"),
        )
        .pos("key")
        .field::<String>("parentKey", true)
        .change(),
        leaf(
            "knowledge history",
            "List document events",
            Revision("list"),
        )
        .pos("key")
        .page(page),
        leaf(
            "knowledge revision",
            "Read historical text, optionally from a character offset",
            Revision("get_revision"),
        )
        .pos("key")
        .field::<i64>("version", true)
        .field::<usize>("charOffset", false)
        .markdown(),
        leaf(
            "knowledge restore",
            "Restore document text from a source version",
            Revision("restore"),
        )
        .pos("key")
        .field::<i64>("sourceVersion", true)
        .field::<String>("reason", false)
        .change(),
        leaf(
            "knowledge archive list",
            "List archived records",
            Archive("list"),
        )
        .page(page),
        leaf(
            "knowledge archive preview",
            "Inspect cascade and removed pins",
            Archive("preview"),
        )
        .pos("key")
        .version(),
        leaf(
            "knowledge archive apply",
            "Archive with token. A cascade requires --confirm true",
            Archive("archive"),
        )
        .pos("key")
        .field::<String>("token", true)
        .field::<bool>("confirm", false)
        .change(),
        leaf(
            "knowledge unarchive",
            "Return one record without edges or pins",
            Archive("restore"),
        )
        .pos("key")
        .change(),
        leaf(
            "knowledge export",
            "Write current records to a new JSON or gzip file",
            Export,
        )
        .field::<String>("root", false)
        .field::<bool>("single", false)
        .field::<bool>("gzip", false),
        leaf(
            "knowledge import preview",
            "Inspect snapshot conflicts",
            Import(false),
        )
        .field::<String>("parent", false),
        leaf(
            "knowledge import apply",
            "Apply reviewed snapshot with plan hash",
            Import(true),
        )
        .field::<String>("parent", false)
        .field::<String>("planHash", true)
        .write(),
        leaf("work list", "Find tasks with filters and paging", Find).fields(schema::<w::Find>()),
        leaf(
            "work get",
            "Inspect a card, available actions and optional recent events",
            Card,
        )
        .pos("item")
        .fields(variant::<w::Read>("type", "card")),
        leaf(
            "work read",
            "Batch 1–10 task views. See schema for read selectors",
            Tasks,
        )
        .fields(schema::<c::GetTasks>()),
        leaf("work create", "Create a planned task", Task)
            .fields(schema::<w::Create>())
            .file("description")
            .write(),
        leaf("work update", "Patch task definition", Plan("update"))
            .fields(schema::<w::Patch>())
            .file("description")
            .task(),
        leaf("work link", "Reference a Knowledge document", Link)
            .pos("item")
            .field::<String>("key", true)
            .write(),
        leaf("work unlink", "Remove a reference by relation ID", Unlink)
            .field::<String>("relationId", true)
            .write(),
        leaf(
            "work comment",
            "Comment without changing task version",
            Activity("comment"),
        )
        .fields(variant::<c::Comment>("type", "comment"))
        .file("body")
        .pos("item")
        .write(),
        leaf(
            "work progress",
            "Record progress against the current task",
            Activity("progress"),
        )
        .fields(variant::<c::Progress>("type", "progress"))
        .file("summary")
        .task(),
        leaf(
            "work archive",
            "Archive a closed task",
            TaskArchive("archive"),
        )
        .task(),
        leaf(
            "work unarchive",
            "Restore an archived task",
            TaskArchive("restore"),
        )
        .task(),
        leaf(
            "work report",
            "Save evidence at its current version",
            Execute("report"),
        )
        .fields(schema::<w::Report>())
        .file("result")
        .task(),
        leaf(
            "work submit new",
            "Save a new report and request review",
            Submit("new"),
        )
        .fields(variant::<w::Submission>("type", "new"))
        .file("result")
        .task(),
        leaf(
            "work submit existing",
            "Submit a saved report with its original evidence",
            Submit("existing"),
        )
        .fields(variant::<w::Submission>("type", "existing"))
        .task(),
        leaf(
            "search",
            "Search both scopes or one scope with its own cursor",
            Search,
        )
        .pos("query")
        .field::<fourdt_core::search::Scope>("scope", false)
        .field::<fourdt_core::search::Lifecycle>("lifecycle", false)
        .page(&schema::<fourdt_core::search::Search>()["properties"])
        .field::<String>("knowledgeAfter", false)
        .field::<String>("workAfter", false),
        leaf("storage status", "Show the installation summary", Status),
        leaf("storage doctor", "Check integrity and history", Doctor),
        leaf("storage reindex", "Rebuild derived search data", Reindex),
        leaf(
            "storage backup",
            "Write a full backup to a new file",
            Backup,
        ),
        leaf(
            "storage verify",
            "Verify by a disposable restore, no database selection",
            Verify,
        ),
        leaf(
            "storage restore",
            "Restore into an explicitly selected empty database",
            Recover,
        ),
        leaf("mcp", "Serve MCP over stdio", Mcp).stream(),
        #[cfg(feature = "web")]
        leaf("web", "Run the local Web host", Web).stream(),
    ];
    for (path, view) in [
        ("knowledge parents", "parents"),
        ("knowledge children", "children"),
        ("knowledge references", "references"),
    ] {
        specs.push(
            leaf(path, "Read one page of links", Get(view))
                .pos("key")
                .page(page),
        );
    }
    for (path, tag, help) in [
        (
            "work move",
            "move",
            "Move among siblings with all affected group versions",
        ),
        (
            "work epic-move",
            "epic_move",
            "Move an epic with its order version",
        ),
        (
            "work dependency",
            "dependency",
            "Add or remove a prerequisite",
        ),
    ] {
        specs.push(
            leaf(path, help, Plan(tag))
                .fields(variant::<w::Plan>("type", tag))
                .task(),
        );
    }
    for (path, tag, help) in [
        (
            "work start",
            "start",
            "Start, resume after blockers or reopen with a reason",
        ),
        (
            "work complete",
            "complete",
            "Complete directly if review is optional",
        ),
        ("work accept", "accept", "Accept the reviewed report"),
        (
            "work rework",
            "rework",
            "Request changes to the reviewed report",
        ),
        (
            "work withdraw-review",
            "withdraw_review",
            "Withdraw review with a reason",
        ),
        (
            "work return-to-plan",
            "return_to_plan",
            "Return to planning with a reason",
        ),
        ("work cancel", "cancel", "Cancel with a reason"),
    ] {
        specs.push(
            leaf(path, help, Execute(tag))
                .fields(variant::<w::Execute>("type", tag))
                .task(),
        );
    }
    for (path, tag) in [
        ("work blocker ask", "input_required"),
        ("work blocker external", "external"),
    ] {
        specs.push(
            leaf(path, "Record a manual obstacle", Obstacle(tag))
                .fields(variant::<w::Obstacle>("type", tag))
                .field::<String>("previousBlockerId", false)
                .task(),
        );
    }
    for (path, tag) in [
        ("work blocker answer", "answer"),
        ("work blocker resolve", "resolve"),
    ] {
        specs.push(
            leaf(
                path,
                "Respond to a manual obstacle. Start separately",
                Blocker(tag),
            )
            .fields(variant::<w::Blocker>("type", tag))
            .task(),
        );
    }
    specs.sort_by_key(|s| s.path);
    specs
}
