# Embedding Core in Rust

Choose a local owner application for a private database, or a trusted host when the application selects projects and authorizes users. [Build prerequisites](BUILDING.md#setup) apply to both. Package `fourdt-core` exports `fourdt_core`. `4dt` is the optional executable.

## Interfaces

The supported library entry points below are tested by [an independent package](../tests/consumer). The API is under development. Pin the source revision. SQL tables, internal event encoding and receipt internals are private.

| Caller | Surface and trust |
|---|---|
| Local application, default-features=false | Database, Engine::init/open with unrestricted owner rights, Project, ProjectPatch, knowledge and work types, Command, Engine reads and mutate. Use `Error` and `Result<T>` for [failures](ERRORS.md). |
| Trusted host | Core::init/open, provision, scope(ExecutionContext), Policy and access projections. Authorize verify_project in the host. It checks all domain data in a project. Validate the host journal separately. |
| Host transaction | Core::mutate_with calls Journal::replay, effects and record on the same SQLx connection. Key by project, actor and ID. Store the complete serialized Receipt including authorization requirements. Only Core commits. A callback error rolls back domain and host writes together. |
| Host extensions | SQLx 0.9 AnyConnection. Core::postgres/check_embedded integrate host setup. provision_with and provision_localized_with couple membership to provisioning. administer checks project management, document_action checks write and document management. host_transaction is privileged host-only work. Read projections through project_read_with, resume_with and work_get_with within one snapshot. Never switch connections, commit or do network I/O in callbacks. |
| HTTP host, web-api | Axum 0.8, web_api::Host, route, import and failure. Authenticate first. Preserve raw bytes through input::json or query_params before route. Use input::parse for typed request shapes. |
| Operator | standalone adds maintenance, CLI and stdio. web adds the loopback host and requires a trusted ready bundle. |

Run default-free and feature checks with `python3 -B tests/consumer.py --both`. The negative examples deliberately fail compilation when run individually.

## Run a complete application

From the Core checkout run both examples with the independent package's lockfile. They use private temporary SQLite files and remove them on exit. Success means exit code zero.

```sh
cargo run --locked --manifest-path tests/consumer/Cargo.toml --example owner
cargo run --locked --manifest-path tests/consumer/Cargo.toml --example host
```

For a new application next to `core/`, copy either [owner.rs](../tests/consumer/examples/owner.rs) or [host.rs](../tests/consumer/examples/host.rs) to `src/main.rs`. Copy the [consumer dependencies](../tests/consumer/Cargo.toml), change the Core path to `../core` and keep default features disabled. Generate your own lockfile with `cargo generate-lockfile`, then run `cargo run --locked`. The owner example uses Core, Tokio and tempfile. The host also uses UUID, SQLx and serde_json.

The owner creates a document and a task, searches for the document and reads two task rows. An unavailable neighbor leaves the first card usable. The next two edits start from one version. After the conflict the application checks the target, reads the winning edit, combines both changes under a new ID and verifies the saved answer after reopening.

The host gives registered writers project read and write permissions and no document grants. Its dashboard reads its own outbox in the Project snapshot. The first write deliberately fails after inserting the receipt. Check that both the task and outbox entry disappear, then retry. A second success replays the receipt without duplicating the entry. Removing membership prevents both reads and retries through the same handles. Replace the example's provisioning and simulated identity with authenticated host code. Keep receipt storage private and send queued notifications only after commit.

## Choosing an import

All paths start at `fourdt_core`. Use `search::{Search, Scope, Lifecycle, SearchHit}` across both domains and `input::{json, parse}` at JSON boundaries. Use `Receipt` as an opaque unit. Its internal permission requirements have no host API.

| Cargo features | Additional entry points |
| --- | --- |
| None | `Engine`, `Core`, `Command`, results, host traits, `project`, `knowledge`, `work`, `search`, `error`, `contracts`, `input` |
| `web-api` alone | `web_api` handlers and host trait for authenticated Axum requests |
| `standalone` (default) | `maintenance`, `Engine::local_tasks` and the CLI/MCP executable |
| `web` | Both feature sets plus an embedded site in the executable. See [bundle requirements](WEB.md) |

## Dependencies

Accept [trusted SQLite files](STORAGE.md#local-sqlite) only. Select the database in trusted host code. Keep schema changes and SQL execution under host control, including SQL in callbacks. Do not open an uploaded database to check whether it is safe.

Use Rust 1.94 or newer. Hosts implementing `Policy`, `Journal` or transaction callbacks must use the same SQLx types as Core. Use SQLx 0.9 for these callbacks. The [consumer manifest](../tests/consumer/Cargo.toml) uses `sqlx = { version = "0.9.1", default-features = false, features = ["any"] }`. Core enables the Tokio runtime and both database drivers. For dynamic queries, bind values separately and audit SQL fragments before using `AssertSqlSafe`. Use numbered parameters such as `$1` and `$2` with both drivers.

Cargo resolves a path dependency against the application's lockfile. Core requires `libsqlite3-sys >=0.39.1, <0.41.0` so the bundled SQLite version is at least [3.54.1](https://sqlite.org/releaselog/3_54_1.html). Both checked lockfiles select 0.40.0 (SQLite 3.54.1).

If another dependency pins an incompatible SQLite binding, Cargo cannot link both versions. Update that dependency to a compatible version, run `cargo tree -e features -i libsqlite3-sys` from the host and review the lockfile before rebuilding with `--locked`. Check for one binding with `bundled` and confirm the runtime version with `SELECT sqlite_version()` on the host connection.

## Returning errors

Use `fourdt_core::Result<T>` in applications, Policy futures, Journal methods, transaction callbacks and the HTTP Host, including commit. Propagate Core calls with `?`. Call `web_api::failure` on the returned Error at the outer HTTP boundary. Read [the recovery rules](ERRORS.md) before retrying. The [external host](../tests/consumer/src/errors.rs) demonstrates reconciliation with a fresh ID and receipt recovery with the original ID.

## Host policy

Give only trusted administrative code a `Core` handle. For an empty dedicated embedded database use `Core::init` with a [Policy](../src/host.rs). Reopen with `Core::open`. Provision projects administratively. For each request authenticate the user, resolve their authorized project, construct `ExecutionContext::new(project_uuid, actor_uuid)` using verified UUIDs and pass a scoped `Engine` from `Core::scope` to the handler. Never deserialize that identity from tool arguments.

- Implement `allows` and `knowledge` with the supplied transaction connection. `projection` checks availability in a read snapshot. Use `assignee` to validate assignment against membership. Existing assignments can remain after a membership change. Work visibility is project-wide.
- The local owner has `knowledge::Access::All`. With `Access::Grants`, direct Read, Write and Manage levels propagate down active edges. The strongest path wins. Use the current visibility for reads, history, evidence and receipt replay. Review [Knowledge permissions](KNOWLEDGE.md#documents-and-edges) and [Project restore](PROJECT.md#history-and-restore).
- Read Project with `Engine::project`, `project_history`, `project_revision` or `project_restore_preview`. Send `Command::UpdateProject` or `Command::RestoreProject` through `mutate`. For an MCP boundary use `contracts::AgentUpdate::command` to retain the restricted patch and reason checks. [Policy and rollback tests](../src/foundation_tests.rs) exercise transaction behavior.

## Typed Knowledge reads

Use `fourdt_core::knowledge` in every profile. All methods require project read permission and use a fresh authorized snapshot. The [external client](../tests/consumer/src/notes.rs) exercises these operations on both databases. Use these matches and field reads.

| Engine call | Result | What to inspect |
| --- | --- | --- |
| `knowledge_read(request)` | `ReadResult` | Match `Root(list)`, `Catalog(list)` or `Batch { records }`. Both lists give the visible `total`, sorted `records` and `next_cursor`. A root has no visible active parent. |
| `knowledge_tree()` | `Tree` | Each active key appears once in `records`, with all visible parent keys. |
| `archive_list(limit, after)` | `Listing` | Only readable archived entries. List timestamps are Unix milliseconds. |
| `knowledge_history(key, limit, after)` | `Page<Event>` | Newest first. Match `event.action` on `EventAction`. Linked and unlinked events carry the parent and edge version. A hidden parent hides the whole event. A revision restore carries the source version. |
| `knowledge_revision(key, text_version)` | `Revision` | The original `record`, `actor_id`, `at_ms`, `action` and `reason`. Use the material's `textVersion` from Work. Archive and return advance the document version without creating text. |
| `archive_preview(key, version)` | `ArchivePlan` | Read `records` (key to version), `links` (parent, child, edge version), `removed_pins` and optional `project_version` directly. The transport wrapper `preview` belongs to `contracts::PreparedRead`. |
| `import_preview(&bundle, parent)` | `transfer::Plan` | Review `creates`, `unchanged`, `conflicts`, source counts and `bundle.links()`. Each conflict gives its kind, existing version, changed fields, allowed actions and suggested key. |

For a batch, pass 1–10 distinct keys. Iterate in request order and keep each `ReadRow.key`. Match `row.outcome` on `Outcome::Found { version, view }`, `Failed { error }` or `Rejected { error, version, total_lines }`. A hidden, archived or missing document gives the same `ReadError::ResourceUnavailable`. Invalid relation pagination also gives no version. On `SelectionError::VersionConflict` discard old offsets and restart using the disclosed version. Invalid batches, oversize responses and storage failures can fail the entire call. For lists, relations and history pass the opaque cursor back unchanged with the same filters. Stop at `None` and restart on `invalid_cursor`.

Match `DocumentView` for the projection. Metadata includes counts and at most ten keys per side. Request `Parents` or `Children` to page through neighbors, whose versions belong to edges. `References` lists incoming Work links. `Mode::Version` is a Rust-only selector. `Full` contains the complete text within the batch budget. For longer reads use `Body::Text` starting at zero and follow `body.next_char` in Unicode scalars. `Mode::Outline` and `Body::Headings` yield `Outline`. Follow `next_heading` by index. Use one-based inclusive lines for truncated titles. `Sections` contains merged excerpts. See [read limits](KNOWLEDGE.md#read-and-edit).

Both previews are read-only. Archive requires Write, Manage on affected documents and link endpoints, and ManageProject for pins. Pass the unchanged token to `knowledge::Mutation::Archive`. A cascade requires explicit confirmation. False always declines. Export and import preview require unrestricted Knowledge access. Retain the original Bundle and parent, pass `plan.plan_hash` to `transfer::Import`, and supply a `transfer::Resolution` for each conflicting source key. An unchanged import adds no revision. Execution rechecks write access and the plan. On `stale_plan` review a fresh preview and use a new command ID for changed arguments. Retry an unknown outcome with the identical ID and command.

For adapters, match `contracts::Prepared::Read(response)` and serialize the `PreparedRead` once. A historical body is a String for `Revision` and a `TextPage` for `Text`. `Prepared::Write` still requires the host journal.

## Typed Work reads

For `work_get`, `work_get_with`, `projected_work` and, under `standalone`, `local_tasks`, use `work::WorkRow`. Match `row.result` and retain `row.item` even on error. The [external example](../tests/consumer/src/tasks.rs) runs every selector on a provisioned host. The [read contract](WORK.md#reads) also applies to Rust.

| Request | Successful WorkView and fields |
| --- | --- |
| No selector or Card | Card with `card`, optional recent `activity` and host-only `knowledge_count`. Check `outcome_truncated` and `knowledge_truncated` before treating previews as complete. |
| Plan | Plan with full criteria, description, dates and both order versions. Use `version` for task writes, `basis_version` for report validity and `outcome_version` for dependents. |
| Report, CurrentReport | Report with full result, verification, saved materials, optional Review and `current`. The current pointer can still refer to outdated evidence. |
| Reports | Reports with a 240-character preview, optional Decision and freshness per entry. |
| Blocker, Blockers, BlockerAnswers | One blocker, a page of blockers or a page of answers. A missing resolution means the blocker remains open. |
| Activity | Events with typed EventDetails. Comments can share a task version. Use `seq` for ordering. |
| Dependencies, Dependents, Children | Separate pages of TaskSummary. |
| References | Outgoing active document references under current grants. |

The outer error covers authorization, storage, invalid batches and the 524288-byte response budget. A row can instead return `InvalidLimit`, `InvalidActivityLimit`, `InvalidCursor` or `ResourceUnavailable`. For a page, pass `next_cursor` back as `after` with the same scope and selector until absent. Restart after a cursor rejection. Do not infer existence from an unavailable resource.

`Stored<T>` exposes fields by shared reference. Use `into_inner()` to move them. It keeps the authorized serialized field order for CLI output. Match `SavedMaterial::Knowledge { record_id, version, text_version, .. }` to identify the original revision. Load the text with `knowledge_revision` using the key and text version under current grants. Activity links carry no revision. Hidden documents become `Unavailable` in both forms.

Local `work_get` keeps MCP cards compact. Use `local_tasks` for local CLI or Web actions. Embedded reads include actions. Inspect `card.actions.as_ref()` by `Action` and match `Denial` in the returned reasons. Advice covers state and permissions in this snapshot. A closed or archived ancestor blocks reopening (`Denial::AncestorClosed`). If the actor cannot read a Knowledge material on the current submission, both review decisions return `Denial::ResourceUnavailable` without naming the target. Earlier submissions do not restrict a new report. See the [guard examples](../tests/consumer/src/tasks/guards.rs). Execution checks again, including argument validity, version, report identity and access to evidence.

The callbacks of `work_get_with` and `projected_work` receive owned typed rows and return any host result. Core commits on success and rolls back on failure. Use the provided connection only and avoid transaction control and network calls. Only embedded engines accept a nonempty projection vector, one per request. On Activity use `event` for one sequence (WorkView::Event, outside the page budget) or, on PostgreSQL, `events` for a list of event names. Leave unused options at their defaults.

## Typed search and Work lists

Both reads are available without default features and require project read permission. A scoped engine also applies the actor's current Knowledge grants. The [external client](../tests/consumer/src/search.rs) exercises both reads, including a change of grants.

- `Engine::search` returns `fourdt_core::Page<fourdt_core::search::SearchHit>`. Pass a single `search::Search`. Match each element of `page.items` on `SearchHit::Knowledge(doc)` or `SearchHit::Work(task)`. Use `doc.key` or `task.item` to follow a result. The serialized `ref` is derived from that identifier. Check `approximate` independently of the optional [fragment](SEARCH.md#results-and-pages).
- `Engine::work_find(work::Find)` returns `work::WorkList`. Read `row.task.status`, `row.task.version`, `row.attention` and `row.matched` on its items. The JSON form flattens the summary and omits `match` without a query. For [manual order](WORK.md#reads) set `parent` to `Some(None)` for roots or `Some(Some(number))` for direct children. With no filter (`None`) there is no sibling `order_version`. The project-wide `epic_order_version` is always present.
- Pass `next_cursor` as `after` with the original filters. Stop at `None`. On `invalid_cursor` discard the old continuation and start again. Never use an order version as a cursor.

## Typed Project reads

These methods are available with `default-features = false`. Import the result types from `fourdt_core::project` and the task types from `fourdt_core::work`. The editable `Project`, `ProjectPatch` and `ImportantKnowledge` are also available at the crate root. All reads require `Read`. History and restore previews also require `ManageProject`.

| Engine call | Result inside `fourdt_core::Result` | How to use it |
| --- | --- | --- |
| `project()` | `Project` | Use `version` for a patch. Visible pins contain keys and zero-based positions. A filtered list may have gaps and cannot replace hidden pins. |
| `resume()` | `Resume` | Check `project.project_id` and `project.actor_id` (UUID strings). Read `project.important_knowledge` for live titles and versions. `knowledge` and `work` each contain at most ten entries. `work_summary` counts all unarchived tasks, including zero counts. |
| `project_history(before)` | `History` | Start with `None`. Read up to 20 `RevisionMetadata` entries newest first. Pass `Some(version)` for versions strictly below it. Stop when `next_before` is `None`. |
| `project_revision(version)` | `Revision` | Inspect `revision.origin`, `reason`, `actor_id`, `changed_at_ms` (Unix milliseconds) and `changed_fields`. Compare the historical `project` with its visible `knowledge` bindings. Order by version, even when times tie. |
| `project_restore_preview(expected, source)` | `RestorePlan` | Review the target state, differences, returning documents and removed pins. No write occurs. Both pin lists must be readable. |

Each call sees a new authorized snapshot. A `KnowledgeBinding` identifies a document by `record_id`. Its `version` is the document revision recorded when Project changed. Use `text_version` with `knowledge_revision` to open the text, including after archive transitions. Compare `current_version` and `archived` for the state at read time. Editing a document leaves the historical binding intact. Revoking access hides the pin and the binding on subsequent reads.

Read fields directly and match on enums such as `project::Origin`, `work::Status` and `work::AttentionReason`. For example, `context.work_summary.in_progress` counts tasks in progress. A task without an assignee has `assignee_user_id == None`. A task without an alert has `attention == None` and an empty `attention_reasons`. In a JSON adapter, serialize once at the boundary with `serde_json::to_value(&context)?`. This preserves `workSummary.in_progress`, a null `attention` and omission of empty reasons and absent assignees. The [CLI](../src/cli/run.rs) and [Web overview](../src/web/mod.rs) demonstrate full and selective projections.

For a [restore](PROJECT.md#history-and-restore), pass `plan.expected_version`, `plan.target.version` and the unchanged `plan.token` as `version`, `source` and `token` in `Command::RestoreProject`. Set `return_archived` only after explicit consent for every key in `plan.archived`. This requires project `Write` and document `Manage`. A missing confirmation fails with `archive_confirmation_required`. A changed document, even one being unpinned, can give `stale_plan`. A changed Project gives `version_conflict`. Inspect `err.version_target()` and `err.current_version()`, read again and review a fresh preview before sending revised arguments under a new ID. On an unknown outcome retry the identical command and ID. Replays check current rights. A no-op leaves the Project version unchanged.

### Read extensions for hosts

Both callbacks can return any owned host result `T` without implementing serialization. `project_read_with` receives the connection, execution context, visible Project and effective Knowledge access. `resume_with` receives the connection and a typed `Resume`. Read only through that connection and apply your own access rules to host data. Core owns the transaction. Do not switch connections, start another transaction, commit or call the network in the callback. An error propagates to the caller and rolls back the transaction.

For example, a trusted host with a project-wide notifications table can join its own count to the Project name. The [external host](../tests/consumer/src/project.rs) also exercises both callbacks during concurrent commits.

```rust
use fourdt_core::Engine;

struct Overview {
    name: String,
    notifications: i64,
}

async fn overview(engine: &Engine) -> fourdt_core::Result<Overview> {
    engine.resume_with(async |conn, context| {
        let notifications = sqlx::query_scalar(
            "SELECT count(*) FROM notifications WHERE project=$1"
        )
        .bind(&context.project.project_id)
        .fetch_one(conn)
        .await?;
        Ok(Overview { name: context.project.name, notifications })
    }).await
}
```

## Typed writes

In every profile, `Engine::mutate` and `Core::mutate_with` return `fourdt_core::Result<MutationResult>`. Import the [command results](../src/mutation.rs) from the crate root. Read `answer.replayed` and match on `answer.outcome`. Only transport code needs `serde_json::to_value(&answer)?`. This gives the flat response, including `replayed`. The command determines the Rust variant when several operations have the same JSON fields.

| MutationOutcome | Fields and variants |
| --- | --- |
| UpdateProject, RestoreProject | Read `version`, `changed` and `changed_fields`. An unchanged save keeps the version and has an empty field list. |
| Knowledge | Match `KnowledgeChange`. Create, Update, RestoreRevision and Restore give a key and document version. Link gives the two keys, edge version and active flag. Archive gives counts and a project version only when pins changed. Import includes the source-to-target key map and counts. |
| Work | Match `WorkChange`. Create includes `requires_review`. BlockerCreated adds `blocker_id`. Archive gives `archived` while ArchiveUnchanged only carries task state. Plan, Execute, Activity and Blocker carry task state. Relation returns only `changed` and `relation_id`. |

Use `WorkChange::task()` for the common task state. A comment has `changed == true` without advancing the version. Inspect `status`, `cycle_id`, `basis_version` and `outcome_version` independently. A task without a result has `result == None`. Direct completion can return `Some(work::TaskResult::Completed(None))`. See [typed writes](../tests/consumer/src/mutations.rs) and [import](../tests/consumer/src/notes.rs).

The first success has `replayed == false`, including a no-op. After a lost reply retry the identical command, project, actor and ID. A successful retry returns the original outcome with `replayed == true`, even after later edits. A changed request under that ID gives `idempotency_conflict` if still authorized. For `version_conflict` read current state and use a fresh ID for revised arguments. Core rejects malformed answers and contradictions with the authorized command with `invalid_receipt_result`. For example, an acceptance must name the requested report. Core does not run the command again or compare the saved outcome with today's task. A journal must protect its own integrity. A plausible replacement for a generated ID cannot always be detected from the command. Investigate storage before attempting another write.

### Constructing a Work command

Use `work::Mutation::Plan { item, expected_version, action }`. The same fields identify Execute, Blocker and Archive. Obtain `item` and `expected_version` from the task, even when a move also needs group counters. Pass `Activity { item, action }` for comments and progress. Only `work::Activity::Progress` takes `expected_version`. An adapter accepting top-level `expectedVersion` can call `contracts::Activity::command` once. Serializing a Rust command directly produces the representation used for retry identity. Use the documented request schema for each transport.

All three patches implement Default. Specify only the fields to edit. For example, a task title edit is `work::Patch { title: Some(title), ..Default::default() }`.

| Desired change | ProjectPatch.brief | knowledge::Patch.summary | work::Patch.description |
| --- | --- | --- | --- |
| Keep | `None` | `None` | `None` |
| Clear | `Some(String::new())` | `Some(None)` | `Some(None)` |
| Replace | `Some(text)` | `Some(Some(text))` | `Some(Some(text))` |

The same nested options apply to task assignee, expected outcome, priority, start date and duration. To remove all labels, criteria, tags or pins pass an empty vector inside Some. A project name or task title must remain nonblank. For Knowledge choose either a complete body or a sequence of exact replacements.

With the current version, identical Project fields and unchanged Work plans return `changed == false`. The task version, report basis and current evidence are preserved. A Knowledge update that normalizes to the same record fails with `empty_change` and leaves the document version intact. A stale version still conflicts. See the [executed patch cases](../tests/consumer/src/mutations.rs).

## Transactions

When a host needs side effects use `Core::mutate_with`. Key a journal by project, actor and mutation ID. Pass the complete serialized `Receipt` back on replay. Core checks current rights and command identity before releasing the stored answer. A replay leaves the host effects untouched. On first execution inspect `Effects`, including `reactivated` documents. Use the supplied SQLx connection for host writes and journal updates. A callback error rolls back both. See [the coordinator](../src/transaction.rs) and [safe retries](ERRORS.md#safe-retries).

### Administrative reports

In every profile, authorize the operator and select the project in the host **before** calling `Core::verify_project(uuid)`. Its read snapshot covers the complete project, including archived and restricted records. Check the external journal separately. Keep this capability away from ordinary requests. A scoped `Engine` and the MCP catalog do not expose it. See [host responsibilities](HTTP.md#host-responsibilities) and the [external host](../tests/consumer/src/main.rs).

For a Rust client moving from JSON, replace `value["nextItem"]` with `report.next_item` after propagating the error with `?`. The common `fourdt_core::ProjectReport` has a UUID `project_id`, separate `schema_version` and `project_version`, counts of `tasks`, `knowledge` documents, `knowledge_revisions` and Work `activity` events, and the next Work number. A failed check returns an error. A successful report has `ok == true`.

With `standalone`, import `fourdt_core::maintenance` for [owner operations](STORAGE.md#back-up-verify-and-recover). Use these return values directly after `.await?`.

| Operation | Success type | Access |
| --- | --- | --- |
| `doctor(db)` | `ProjectReport` | `report.project_id` |
| `reindex(db)` | `maintenance::ReindexReport` | `report.project`, `report.reindexed` after commit |
| `backup(db, path)` | `maintenance::BackupReport` | `report.project`, `report.bytes` in the published compressed file |
| `verify(path)`, `restore(db, path)` | `maintenance::RestoreReport` | `report.project`, `report.rows` inserted from the archive, excluding the regenerated schema marker |

`verify` runs the same restore into disposable SQLite. Only `restore` writes to your destination. Compare snapshots with writers paused. CLI and Web JSON keep the common fields at the top level. See the [executable owner example](../tests/consumer/src/bin/operator.rs).

## Rust library

From `core` build the library alone. This checks the locked dependencies and fills Cargo's cache for the example.

```sh
cargo build --locked --lib --no-default-features
```

Expect a successful build and `target/debug/libfourdt_core.rlib`. Create a **new sibling** application. Cargo builds the path dependency itself. The copied lockfile gives the application a starting set of dependency versions. Cargo will update its copy for the new package.

```text
parent/
  core/Cargo.toml
  demo/Cargo.toml
  demo/Cargo.lock
  demo/src/main.rs
```

**Linux and macOS**, from `core`

```sh
mkdir ../demo
mkdir ../demo/src
cp Cargo.lock ../demo/
cd ../demo
```

**Windows PowerShell**, from `core`

```powershell
New-Item -ItemType Directory -Path ..\demo
New-Item -ItemType Directory -Path ..\demo\src
Copy-Item .\Cargo.lock ..\demo\
Set-Location ..\demo
```

Save the next two files as UTF-8 in `demo`.

**`Cargo.toml`**

```toml
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
fourdt-core = { path = "../core", default-features = false }
tokio = { version = "1", features = ["macros", "rt"] }
```

**`src/main.rs`**

```rust
use fourdt_core::{Database, Engine};

#[tokio::main(flavor = "current_thread")]
async fn main() -> fourdt_core::Result<()> {
    let path = std::env::args_os().nth(1).expect("pass a new SQLite path");
    let db = Database::Sqlite(path.into());
    let engine = Engine::init(db.clone(), "Demo", "Plan the next release").await?;
    let first = engine.project().await?;
    assert_eq!(first.name, "Demo");
    assert_eq!(first.brief, "Plan the next release");
    assert_eq!(first.version, 1);
    let context = engine.resume().await?;
    assert_eq!(context.project.name, first.name);
    assert_eq!(context.work_summary.planned, 0);
    let history = engine.project_history(None).await?;
    assert_eq!(history.next_before, None);
    let initial = engine.project_revision(history.items[0].version).await?;
    assert!(matches!(initial.revision.origin, fourdt_core::project::Origin::Init));
    let plan = engine.project_restore_preview(first.version, initial.project.version).await?;
    assert!(plan.changed_fields.is_empty());
    let same = || fourdt_core::Command::UpdateProject {
        version: first.version,
        reason: "Confirm brief".into(),
        patch: fourdt_core::ProjectPatch {
            brief: Some(first.brief.clone()),
            ..Default::default()
        },
    };
    let written = engine.mutate("confirm-brief", same()).await?;
    assert!(!written.replayed);
    match &written.outcome {
        fourdt_core::MutationOutcome::UpdateProject(change) => {
            assert!(!change.changed && change.changed_fields.is_empty());
            assert_eq!(change.version, first.version);
        }
        _ => unreachable!(),
    }
    let stale = fourdt_core::Command::UpdateProject {
        version: first.version + 1,
        reason: "Check conflict".into(),
        patch: fourdt_core::ProjectPatch {
            brief: Some("Draft".into()),
            ..Default::default()
        },
    };
    let err = engine.mutate("draft", stale).await.unwrap_err();
    assert_eq!(err.kind(), fourdt_core::error::Kind::Conflict);
    assert_eq!(err.code(), "version_conflict");
    assert_eq!(err.version_target(), Some(fourdt_core::error::VersionTarget::Project));
    assert_eq!(err.current_version(), Some(first.version));
    assert!(!err.retryable());
    drop(engine);

    let reopened = Engine::open(db).await?;
    let retry = reopened.mutate("confirm-brief", same()).await?;
    assert!(retry.replayed);
    assert_eq!(retry.outcome, written.outcome);
    let saved = reopened.project().await?;
    assert_eq!(saved, first);
    println!(
        "Reopened {} v{}: {}",
        saved.name, saved.version, saved.brief
    );
    Ok(())
}
```

Run in `demo` with a fresh temporary directory. The program drops its only engine handle before reopening the file. Keep `demo/Cargo.lock` for subsequent builds.

**Linux and macOS**

```sh
data=$(mktemp -d)
cargo run --offline -- "$data/demo.sqlite"
```

**Windows PowerShell**

```powershell
$data = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $data | Out-Null
cargo run --offline -- (Join-Path $data 'demo.sqlite')
```

Expect `Reopened Demo v1: Plan the next release` and exit code 0. You can now remove the temporary directory you created. These `Engine` entry points grant full local owner access. For a host serving multiple users, see [host policies](#host-policy) and the [external client](../tests/consumer/src/main.rs).
