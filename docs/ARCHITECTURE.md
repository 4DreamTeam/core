# How Core processes a request

**Single source of truth for business rules.** Define each business rule in one place.
Every component that makes a decision based on that rule uses the same implementation.

For example, if a task cannot be completed, start with
[GraphFacts::reasons](../src/work/rules.rs). For a missing document in a response,
start with [Knowledge access](../src/knowledge/graph.rs). For a retry that returned
a previous result, start with [Engine::run](../src/transaction.rs).

## Package and dependency map

[One Cargo package](../Cargo.toml) builds the library and, with `standalone`, the
`4dt` binary. The [consumer](../tests/consumer/src/main.rs) is an independent test
package. It uses the same public imports as a host.

| Cargo options | What they enable |
| --- | --- |
| `--no-default-features` | Local and embedded library, domain operations, storage and verification |
| `--no-default-features --features web-api` | Library plus shared Axum handlers and the HTTP host interface |
| Default (`standalone`) | CLI, [MCP 2026-07-28 over stdio](MCP.md) and local maintenance |
| `--features web` | Standalone with HTTP and [embedded assets](WEB.md) supplied at build time |

Follow the calls from top to bottom.

1. [CLI](../src/cli/mod.rs), [MCP](../src/mcp.rs) and [HTTP](../src/web_api/mod.rs)
   decode requests using [input validation](../src/input.rs) and
   [contracts](../src/contracts.rs). Transport errors and operation failures have
   different boundaries. See [errors](ERRORS.md).
2. [Engine](../src/lib.rs) carries a trusted scope and policy. Reads enter a
   domain method. Writes enter the [transaction coordinator](../src/transaction.rs)
   as a typed command.
3. [Project](../src/project.rs) owns context, settings and revision history.
   [Knowledge](../src/knowledge/mod.rs) owns records, revisions, edges and grants.
   [Work](../src/work/mod.rs) owns tasks, order, cycles, blockers, reports and events.
   A live task link follows the current document. A report pins a historical
   record and version through Knowledge, subject to current access.
4. Domains supply fields to [project search](../src/search/mod.rs) and call the
   [index writer](../src/search/index.rs) in the mutation transaction.
   [Pagination](../src/pagination.rs), [time](../src/time.rs) and
   [JSON checksums](../src/checksum.rs) are shared internal modules.
5. [Storage](../src/storage.rs) opens SQLx connections, establishes transaction
   isolation and installs the [schema](../src/schema.sql). Domain SQL stays with the
   operation that understands its scope, ordering and visibility.

### Trust boundary

The host authenticates the caller and selects the project. Standalone gets the
local identity from the installation. An embedded host supplies an
[ExecutionContext and Policy](../src/host.rs) and obtains an Engine with
`Core::scope`. Never take that authority from the request body. Policy callbacks
read mutable grants on the provided connection. A host with direct database
access is trusted to protect data, including data omitted from projections.

A host can supply a [Journal](../src/transaction.rs) to `Core::mutate_with`.
Store host effects and receipts on the same connection. A failed callback
rolls the entire operation back. Keep irreversible external actions out of
these callbacks. See [the Rust interfaces](RUST.md#interfaces) for the different host roles.

## Trace a command through both transports

Assume task 7 is planned at version 3 and permits direct completion.
Send this body to `POST /api/v1/projects/local/work/7/execute` on Standalone.

```json
{"expectedVersion":3,"clientMutationId":"check-7","action":{"type":"complete"}}
```

The equivalent arguments for MCP `work_execute` include the task number.

```json
{"item":7,"expectedVersion":3,"clientMutationId":"check-7","action":{"type":"complete"}}
```

1. [HTTP routing](../src/web_api/tasks.rs) injects the path item exactly once.
   The [local HTTP host](../src/web/routes.rs) implements `Host::commit`.
   [MCP](../src/mcp.rs) gets the item from its input. Both produce
   `Command::Work(work::Mutation::Execute { item, expected_version, action })` and call `Engine::mutate`.
2. [Engine::run](../src/transaction.rs) hashes the project, actor, mutation ID and
   command. `Engine::begin` takes the project write lock and checks read and
   write permission. SQLite starts an immediate transaction. PostgreSQL locks
   the project row for update.
3. Before applying a command, Core checks access requirements and looks up the
   receipt. A matching retry rechecks saved requirements and returns the saved
   answer with `replayed: true`. It does so even if the task has since advanced.
   Reusing the ID with different content fails with `idempotency_conflict`.
4. On a miss, [Work::change](../src/work/mod.rs) loads the task and checks the
   expected version and archive state. [Execution](../src/work/execution.rs)
   obtains current graph facts and uses [the rules](../src/work/rules.rs).
   Completion requires a planned or in-progress task, no open blockers, unmet
   dependencies or unfinished children, and no required review. Voluntary
   submission is still possible when review is optional.
   [History verification](../src/work/integrity.rs) reuses the same source-state
   rules and outcome changes while checking the recorded event sequence.
   It cannot infer past blockers from the current graph.
5. The transition marks the outcome completed, ends the cycle and advances the
   outcome version. `Work::save` writes the next task version and the
   `completed` event. Changes propagate to affected tasks in the same transaction.
   Both write entry points assemble a [typed outcome](../src/mutation.rs).
   The coordinator runs host effects, checks grants and serializes the result
   into the receipt before recording it and committing. On replay it selects
   the result variant using the verified command and decodes the receipt before
   commit. A malformed answer aborts the retry without executing the command.

A card cannot authorize a write. A command also validates its arguments.
Reopening requires a reason. Decisions require the named current report and
access to its materials. When resuming a blocked task with zero open blockers,
Core inspects its history before leaving the blocked state.

## Trace a card read

`GET /api/v1/projects/local/work/7` and MCP `work_get` with
`{"items":[{"item":7}]}` converge in [Engine::read_tasks](../src/work/read.rs).

* `Batch::prepare` validates 1–10 selectors. A card and a plan for the same
  item are distinct. Changing only the card's recent event count does not
  create a distinct selector.
* One read transaction covers policy, grants, the batch and host decoration.
  PostgreSQL uses a repeatable read snapshot. `Batch::load` fetches task
  snapshots, order versions and graph counts together, then visible live links
  for the requested cards and references. [Action guards](../src/work/read/guards.rs)
  add at most one recursive query for reopening and one query for the current
  submissions under restricted grants. Ten cards with the same guards use the same number
  of queries as one. Explicit recent activity adds a query per requested card.
* `Views::render` walks input order. Missing items and invalid page selectors
  can yield row errors alongside successful views. [List reads](../src/work/read/lists.rs)
  limit history in SQL, redact inaccessible materials and use lookahead for
  continuation. Link counts and pages use the visible links.
* Web and embedded cards include allowed actions and ordered reasons. A command
  reports one failure in command priority order. Compact local MCP omits the
  action map. Guidance uses the same rules and disappears without write access.
  The plan preserves the full task snapshot. Host decoration receives the
  original connection before commit.

Cursors bind the project, actor, project generation, access argument and
operation-specific selector. Work adds its generation. A cursor is a continuation,
never a permission grant. The maximum page is 100 for Work lists and
`work_find`, 50 for Knowledge and project search.

## Search and recovery

Use `search::{Search, Scope, Lifecycle}` with `Engine::search` for a
[typed page](RUST.md#typed-search-and-work-lists) of `search::SearchHit`.
Knowledge and Work each define `search_fields`. Indexing stores the maximum
field weight per normalized term. Search intersects tokens and stems, respects
lifecycle and visibility, and only retries spelling when the exact intersection
is empty and there are no quoted phrases. Ranking uses exactness, descending
score and the textual key. Phrase checks precede visible pagination. Document
fragments come from the body. Task fragments include the matching field and offset.

[work_find](../src/work/find.rs) searches a literal normalized substring. A match
must fit within one field. SQL narrows the candidates and orders them. Labels,
calendar intervals and possible cross-field matches require filtering before
counting the offset. Placeholders are numbered as each argument is bound.

[Doctor](../src/maintenance/doctor.rs) checks stored terms and task search text
against the same field definitions. Reindex rebuilds derived data in a
transaction. A [Standalone backup](../src/maintenance/archive.rs) preserves
the installation, including history and receipts. Verify and restore check
integrity. [Knowledge transfer](../src/knowledge/transfer.rs) instead imports
current document content and relationships into the destination's own history.

## Adding an operation

For another Work transition, update [typed commands](../src/work/types.rs),
the action mapping, guards and guidance in [rules](../src/work/rules.rs),
and the mutation and event in [execution](../src/work/execution.rs).
Check [history verification](../src/work/integrity.rs), propagation, receipt
requirements and failure codes. Add transport inputs and schemas only where
the operation is exposed. Update the API examples and independent expectations.

Run the [CI commands](../.github/workflows/check.yml) with disposable databases.
Start with [the transition matrix](../tests/work.py) and
[Web/MCP comparisons](../tests/structure.py). Check [policy and rollback](../src/foundation_tests.rs),
[the external consumer](../tests/consumer.py), [recovery](../tests/recovery.py) and
[public contracts](../tests/public_api.py). Use [the Web fixture](WEB.md) to build
without a UI source checkout.

## Terminal entry

[Command definitions](../src/cli/catalog.rs) select typed Core requests and tagged actions. [Parsing](../src/cli/parse.rs) builds clap and the machine description from the same definitions. [Discovery](../src/cli/database.rs) checks trust before the [adapter](../src/cli/run.rs) opens Core. The CLI uses the local owner engine and maintenance entry points directly. Core performs transactional checks and computes card actions for both local CLI and Web. The tree read returns adjacency in one snapshot. Search across both scopes runs two independent Core queries.
