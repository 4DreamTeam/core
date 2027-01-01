use fourdt_core::Result;
use fourdt_core::{
    Command, Engine, error::Failure, input, knowledge::ReadRequest, search::Search, work,
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::tool::schema_for_input,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
        MetaObject, PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
        Tool,
    },
    service::RequestContext,
};
use serde_json::{Value, json};
use std::borrow::Cow;
mod transport;
pub use transport::Stdio;

const VERSIONS: &[ProtocolVersion] = &[ProtocolVersion::V_2026_07_28];

fn server_info() -> Implementation {
    Implementation::new("4dt-core", env!("CARGO_PKG_VERSION"))
}
fn server_meta() -> MetaObject {
    let mut meta = MetaObject::default();
    meta.insert(
        "io.modelcontextprotocol/serverInfo".into(),
        json!(server_info()),
    );
    meta
}

const INSTRUCTIONS: &str = concat!(
    "One local project. Omit project and actor IDs. Start with project_resume and follow userInstructions. ",
    "Reuse statuses and versions from the summary. Use work_find for lists and project_search for text. ",
    "Batch only missing facts in work_get(items). For a plain card send only {\"item\":7}. ",
    "Omit recentActivity entirely unless requesting history (1–10, never 0). For the focus task's last event use recentActivity=1. ",
    "Read evidence directly via current_report, check current and review. For older reports use report by reportId. Open Knowledge materials via knowledge_activity get_revision with version=textVersion. ",
    "For stale reports, read activity and cite the specific event that changed the basis. ",
    "When explaining how to resume a blocked task include the explicit steps in its nextStep. ",
    "Split knowledge_read(records) into batches of 1–10 distinct keys, even for outlines (11 keys → 10 + 1). ",
    "Use body='outline', then request 1–20 sections per record with expectedVersion. ",
    "Headings include descendants. Cite only sections actually read. Read project_resume(view='project') before editing Project. ",
    "Use current expectedVersion where required and a unique clientMutationId per change. Do not start Work unless requested. Reuse only for identical retries."
);

use fourdt_core::contracts::*;
pub struct Server {
    engine: Engine,
}

fn written(result: Result<fourdt_core::MutationResult>) -> CallToolResult {
    reply(result.map(|r| json!(r)))
}
fn reply(result: Result<Value>) -> CallToolResult {
    match result {
        Ok(data) if serde_json::to_vec(&data).is_ok_and(|s| s.len() <= 524288) => {
            CallToolResult::structured(data).with_meta(Some(server_meta()))
        }
        Ok(_) => error(Failure::from(&fourdt_core::Error::from_code(
            "response_too_large",
        ))),
        Err(e) => error(Failure::from(&e)),
    }
}
fn error(failure: Failure) -> CallToolResult {
    let code = failure.code.as_str();
    let mut e = json!(failure);
    if code == "response_too_large" {
        e["hint"] =
            json!("Reduce batch or limit. For Knowledge use charOffset=0 and follow nextChar.");
    } else if code == "expected_1_to_10_unique_ids" {
        e["hint"] = json!("Use 1–10 distinct keys per knowledge_read. Split 11 keys into 10 + 1.");
    }
    CallToolResult::structured_error(json!({"error":e})).with_meta(Some(server_meta()))
}

// The argument type drives both tools/list and dispatch. Failures from a
// known tool are structured results, never Serde diagnostics.
macro_rules! catalog {
    ($($name:ident($args:ty) => $description:literal),+ $(,)?)=>{
        fn tools()->Vec<Tool> {
            vec![$(Tool::new(stringify!($name),$description,schema_for_input::<$args>().expect("object schema"))),+]
        }
        async fn invoke(&self,name:&str,args:Value)->std::result::Result<CallToolResult,ErrorData>{
            match name {
                $(stringify!($name)=>Ok(match input::parse::<$args>(args) {
                    Ok(a)=>self.$name(a).await,
                    Err(e)=>error(Failure::from(&e))
                }),)+
                _=>Err(ErrorData::invalid_params("Unknown tool",None))
            }
        }
    }
}
impl ServerHandler for Server {
    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        if request.is_some_and(|p| p.cursor.is_some()) {
            return Err(ErrorData::invalid_params("Invalid cursor", None));
        }
        let mut result = ListToolsResult::with_all_items(Self::tools());
        result.meta = Some(server_meta());
        Ok(result)
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        self.invoke(
            &request.name,
            Value::Object(request.arguments.unwrap_or_default()),
        )
        .await
        .map(CallToolResponse::Complete)
    }
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(VERSIONS)
    }
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(server_info())
            .with_instructions(INSTRUCTIONS)
    }
}

impl Server {
    pub fn new(engine: Engine) -> Self {
        Self { engine }
    }
    catalog! {
        project_search(Search) => "Search scope='knowledge' or 'work'. Words are combined with AND. Quote phrases for literal matches. Check approximate matches in the source.",
        knowledge_read(ReadRequest) => "Split records into batches of 1–10 distinct keys per call, including outlines. Use {} for roots or view='catalog' for all active records. Each record accepts body='metadata' (default), 'outline', 'full' or {expectedVersion,sections:[heading or {startLine,lineCount}]} with 1–20 sections. Continue nextHeading with {expectedVersion,headingOffset}. For long text use {expectedVersion,charOffset:0} then body.nextChar. For edges use view='parents', 'children' or 'references' instead.",
        knowledge_create(NewNote) => "Create a record with a unique lowercase ASCII key (digits and single hyphens allowed), title, optional summary, tags, Markdown body and parentKeys. Prefer descriptive headings.",
        knowledge_update(Edit) => "Patch title, summary, tags or Markdown using expectedVersion. Supply patch.body or patch.bodyPatch.operations with 1–20 {op:'replace',old,new} edits. Each old must match exactly once.",
        knowledge_link(Edge) => "Add or remove a parent for key. Use expectedVersion=0 to add, or the edge version from knowledge_read(view='parents') to remove. Document versions are separate.",
        knowledge_activity(History) => "List events, get_revision by version (optional charOffset, continue with record.body.nextChar), or restore using sourceVersion, expectedVersion and clientMutationId. Old edges stay unchanged.",
        knowledge_archive(Archive) => "List archived records, preview by key and expectedVersion, then archive with token and clientMutationId. Pass confirm=true for multiple records. False always declines. Restore one record without edges.",
        work_find(work::Find) => "Find tasks by filters or literal text. Omit parent for all levels, use null for roots. For sibling order choose manual with parent. Period uses [from,to). Continue with after=nextCursor.",
        work_get(GetTasks) => "Read 1–10 requests in order. For a plain card send only {\"item\":7}. For recent events use read={\"type\":\"card\",\"recentActivity\":1} (1–10, newest first). Repeat an item for different views or IDs, such as card + current_report or two reports by reportId. For knowledgeTruncated read references. Use plan for full fields, blocker or blocker_answers by blockerId. Page with after=nextCursor.",
        work_create(NewTask) => "Create a planned task. Only title and clientMutationId are required. Optional parent and plan fields. Review defaults to project settings. Returns item and version.",
        work_plan(Plan) => "Update only supplied patch fields, add/remove a dependency, move among siblings with expectedOrders for every affected parent, or epic_move by date and expectedEpicOrderVersion. Read orders with work_find.",
        work_execute(Execute) => "Start or resume explicitly. Reopening needs a reason. Report materials take a Knowledge key and optional label. Saving pins its version. Submit new or existing, accept or request rework by reportId. Complete skips optional review. Withdraw review, return to plan or cancel with a reason.",
        work_activity(Activity) => "Comment without a task version. For progress pass top-level expectedVersion and action.summary. Materials point to Knowledge, Work or web URLs and create no permanent links.",
        work_blocker(Blocker) => "Ask for input or record an external obstacle. Answer or resolve by blockerId. Dependencies clear automatically. Call start after all blockers clear.",
        work_archive(TaskArchive) => "Archive done or cancelled tasks after their children. Restore ancestors first. History and task numbers are preserved.",
        project_relation_update(Relation) => "Add a references link from Work to Knowledge, or remove by relationId. Duplicate adds are safe. Links leave the task version unchanged.",
        project_resume(Resume) => "Read the brief, instructions, important Knowledge and a task preview. Use view='project' for the exact Project and version.",
        project_update(AgentUpdate) => "Change only brief, userInstructions and importantKnowledge with a nonblank reason and expectedVersion. importantKnowledge replaces the whole list (up to 5 existing keys with unique positions 0–4). An empty list clears it.",
    }
    async fn knowledge(&self, request: Result<Prepared>) -> CallToolResult {
        reply(match request {
            Ok(Prepared::Read(data)) => Ok(json!(data)),
            Ok(Prepared::Write(id, command)) => self
                .engine
                .mutate(&id, Command::Knowledge(command))
                .await
                .map(|r| json!(r)),
            Err(e) => Err(e),
        })
    }
    async fn project_search(&self, a: Search) -> CallToolResult {
        reply(self.engine.search(a).await.map(|page| json!(page)))
    }
    async fn knowledge_read(&self, a: ReadRequest) -> CallToolResult {
        reply(self.engine.knowledge_read(a).await.map(|data| json!(data)))
    }
    async fn knowledge_create(&self, a: NewNote) -> CallToolResult {
        self.knowledge(Ok(a.prepare())).await
    }
    async fn knowledge_update(&self, a: Edit) -> CallToolResult {
        self.knowledge(a.prepare()).await
    }
    async fn knowledge_link(&self, a: Edge) -> CallToolResult {
        self.knowledge(Ok(a.prepare())).await
    }
    async fn knowledge_activity(&self, a: History) -> CallToolResult {
        self.knowledge(a.prepare(&self.engine).await).await
    }
    async fn knowledge_archive(&self, a: Archive) -> CallToolResult {
        self.knowledge(a.prepare(&self.engine).await).await
    }
    async fn work_find(&self, a: work::Find) -> CallToolResult {
        reply(self.engine.work_find(a).await.map(|page| json!(page)))
    }
    async fn work_get(&self, a: GetTasks) -> CallToolResult {
        reply(
            self.engine
                .work_get(a.items)
                .await
                .map(|items| json!({"items":items})),
        )
    }
    async fn work_create(&self, a: NewTask) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Create(a.task)),
                )
                .await,
        )
    }
    async fn work_plan(&self, a: Plan) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Plan {
                        item: a.item,
                        expected_version: a.expected_version,
                        action: a.action,
                    }),
                )
                .await,
        )
    }
    async fn work_execute(&self, a: Execute) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Execute {
                        item: a.item,
                        expected_version: a.expected_version,
                        action: a.action,
                    }),
                )
                .await,
        )
    }
    async fn work_activity(&self, a: Activity) -> CallToolResult {
        let (id, action) = a.command();
        written(self.engine.mutate(&id, Command::Work(action)).await)
    }
    async fn work_blocker(&self, a: Blocker) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Blocker {
                        item: a.item,
                        expected_version: a.expected_version,
                        action: a.action,
                    }),
                )
                .await,
        )
    }
    async fn work_archive(&self, a: TaskArchive) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Archive {
                        item: a.item,
                        expected_version: a.expected_version,
                        action: a.action,
                    }),
                )
                .await,
        )
    }
    async fn project_relation_update(&self, a: Relation) -> CallToolResult {
        written(
            self.engine
                .mutate(
                    &a.client_mutation_id,
                    Command::Work(work::Mutation::Relation(a.action)),
                )
                .await,
        )
    }
    async fn project_resume(&self, a: Resume) -> CallToolResult {
        reply(match a.view {
            None => self.engine.resume().await.map(|context| json!(context)),
            Some(View::Project) => self
                .engine
                .project()
                .await
                .map(|project| json!({"project":project})),
        })
    }
    async fn project_update(&self, a: AgentUpdate) -> CallToolResult {
        written(
            async {
                let (id, command) = a.command()?;
                self.engine.mutate(&id, command).await
            }
            .await,
        )
    }
}
