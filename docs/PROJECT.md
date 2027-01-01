# Project

A project has one identity, a current set of instructions and an immutable history. [Standalone](BUILDING.md) opens one project for one local owner. An [embedded host](RUST.md#host-policy) selects the project and actor for each request.

## Resume

Run `4dt project resume --json` or call [MCP](MCP.md#tools) `project_resume` with `{}`. Verify `project.projectId`, `project.actorId` and `project.name` before working. The result contains four parts.

| Field | How to use it |
| --- | --- |
| `project` | Read the brief, language, `userInstructions`, default review setting and version. Follow visible `importantKnowledge` links in position order. Their titles and versions are current. |
| `knowledge` | Up to ten visible active documents, newest update first with ties by key. Important documents are available independently of this list. |
| `work` | Up to ten unarchived tasks ordered by attention, priority, recent activity and item number. Reuse status and version where applicable. |
| `workSummary` | Counts for each task status, excluding archived tasks. |

Use [search](SEARCH.md) or [Work filters](WORK.md#reads) for other records. A summary does not start or assign a task. See [two sessions](AI-AGENTS.md) for a handoff.

## Edit Project

Read `4dt project get --json`, GET the [project base](HTTP.md#project-and-references) or pass `{"view":"project"}` to `project_resume`. The last form wraps the editable state in `project`. Keep the returned version. Omit unchanged fields. A patch must contain at least one field. Unknown fields and explicit nulls fail the entire command.

| Field | Value | MCP update |
| --- | --- | --- |
| `name` | Nonblank, at most 256 UTF-8 bytes | No |
| `brief` | Up to 4,000 characters | Yes |
| `language` | Default `en`. Up to 35 bytes, 2–8 ASCII letters followed by optional hyphen-separated groups of 1–8 ASCII letters or digits | No |
| `userInstructions` | Up to 16,000 characters, set by the project owner for agents | Yes |
| `importantKnowledge` | Replace the entire list with up to five active keys, each with a distinct position from 0 to 4. Keys must be unique. Send `[]` to clear. | Yes |
| `requireReviewByDefault` | Boolean, initially false. Applies when [creating a task](WORK.md#review) without an explicit choice. | No |

The local owner can set all six fields through CLI or HTTP. A host must grant `ManageProject`. Replacing pins requires access to both lists. A reason can have up to 1,000 characters. It is optional in CLI and HTTP. MCP `project_update` requires a nonblank reason and accepts only the three indicated fields. For example, on a fresh project with a visible document `guide` and Project v1, send these arguments.

```json
{"expectedVersion":1,"clientMutationId":"instructions-1","reason":"Record the release plan","patch":{"brief":"Prepare release","userInstructions":"Check evidence against the original report.","importantKnowledge":[{"key":"guide","position":0}]}}
```

One change to any number of fields creates one revision. Sending the same values at the current version returns `changed: false`. A stale version rejects even disjoint edits. Keep your draft, read the new state and review the differences. Give a revised command a new ID. See [safe retries](ERRORS.md#safe-retries).

## History and restore

History starts with v1. Each revision records the full state, actor, time, origin, reason, changed fields and mutation ID when available. `project history` returns up to 20 revisions newest first. Pass `nextBefore` to `--before` for the next page. History and restore require project management permission. Standalone MCP has no Project history or restore tool.

Try this independent example with the [installed CLI](CLI.md) in a new private directory with no database selectors. The two Project updates leave the project at v3 and the document at v2.

<!-- project-history -->
```sh
4dt project init --name Demo
4dt project get --json
4dt knowledge create guide --title Guide --body "Run unit tests"
4dt project update --expected-version 1 --name Atlas --language ru --require-review-by-default true --important-knowledge '[{"key":"guide","position":0}]' --mutation-id edit-1
4dt knowledge update guide --expected-version 1 --body "Run all tests"
4dt project update --expected-version 2 --name Atlas2 --important-knowledge '[]'
4dt project history --json
4dt project get --version 2 --json
4dt project restore preview --expected-version 3 --source-version 2 --json
```

Historical `knowledge` compares `key`, `position`, immutable `recordId`, saved state `version` and `textVersion` with `currentVersion` and `archived` now. Use `textVersion` for a [historical read](KNOWLEDGE.md#history-and-archive). Current permissions apply. Editing a pinned document changes its own version. Task changes likewise leave Project unchanged.

Inspect `target`, `changedFields`, `knowledge`, `removedPins` and `archived`. Stop here to cancel. Copy `token` from this preview to the shell variable `token`. In this example `archived` is empty.

<!-- project-apply -->
```sh
4dt project restore apply --expected-version 3 --source-version 2 --token "$token" --mutation-id back-1
4dt project get --version 4 --json
4dt knowledge get guide --markdown
```

Expect `restoredFrom` 2, the name Atlas, the pin bound to document v2 and the text “Run all tests”. A changed restore creates a new Project revision and binds current document versions. Task results, document text and removed edges stay as they are. Restore [document content](KNOWLEDGE.md#history-and-archive) separately.

Archiving pinned documents removes all affected pins in one revision in the same transaction. Returning a document alone leaves it unpinned. If a Project restore would reactivate documents, review the entire list. Only with consent add `--return-archived` (HTTP `returnArchived: true`). This needs project `Write` permission and `Manage` on each affected document. Core rechecks actor, rights, versions and token, including changes to removed pins. Reactivation and restoration commit together. Preview again after `stale_plan`.

See the [HTTP parameters](HTTP.md#project-and-references), [typed Rust reads](RUST.md#typed-project-reads) and [restore implementation](../src/project/restore.rs).
