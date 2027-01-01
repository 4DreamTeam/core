# HTTP v1 and matching MCP actions

Use `web-api` for shared Axum handlers or [`web`](WEB.md) for a local HTTP server. Each table pairs the request shape with any [MCP tool](MCP.md#tools) using the same operation. See [errors and retry rules](ERRORS.md), [executable requests](../tests/public_api.py), [CLI checks](../tests/cli_contract.py) and [the external Rust client](../tests/consumer/src/main.rs).

## Reading the tables

HTTP v1 paths are relative to `/api/v1/projects/{slug}`. Standalone always selects `local`. The host authenticates and selects the actor and project before dispatch. Send GET fields in the query and other fields in a named JSON object with `Content-Type: application/json` (optional UTF-8 charset). Encode structured query values as percent-encoded JSON. Import uses multipart. No repeated names, unnamed tuples, unexpected fields, mixed actions, body IDs already in paths or extra query fields on writes. The local host caps request bodies at 12 MiB.

For [MCP 2026-07-28](MCP.md#tools), place the named arguments inside `tools/call` → `params.arguments` and supply `params._meta` on every request. Neither project nor actor is an argument. Discover the 18 schemas with `tools/list`. A protocol error has a JSON-RPC error object. For a known tool, check `isError` and read `structuredContent`. The text copy contains the same JSON. A response above 524,288 compact UTF-8 bytes gives `response_too_large`. Reduce the batch or follow the chunk hint.

All listed fields are required unless marked `?`. Omission of optional fields means no filter, no change or the specified default. Null is accepted only where listed. Strings use UTF-8. IDs and opaque cursors are strings. Versions, item numbers, offsets, limits and positions are integers. Versions and task numbers start at 1, offsets at 0. Booleans are JSON true or false. Collections are arrays. Use these conventions throughout the tables.

* **ID** means top-level `clientMutationId`, a nonblank string up to 128 bytes. **V** means top-level `expectedVersion` of the specified object. Every mutation returns `replayed` in addition to the fields shown. Keep the ID and all inputs unchanged when recovering a lost reply.
* **Page** means `limit?` (default 20, maximum 50 for Knowledge and search, 100 for Work) and `after?`. Pass the previous `nextCursor` with the original scope and filters. An invalidated cursor requires a fresh page. Check row-level `error` on batch results.
* Every operation can reject malformed inputs, inaccessible resources or storage failure. Every ID can conflict. Every V can conflict with the current counter. The last column adds action-specific failures or constraints. See [ERRORS.md](ERRORS.md) for the envelope and HTTP statuses.

## Project and references

| HTTP | MCP | Inputs | Success | Additional checks |
|---|---|---|---|---|
| GET /resume (local) | project_resume | None | project, knowledge, work, workSummary | Filtered by current visibility |
| GET base | project_resume | MCP requires view=project for this read | Project fields and version, wrapped in project on MCP | Visible pins only |
| GET /history | — | before? version | items, nextBefore | ManageProject, up to 20 |
| GET /revision | — | version | revision, project, knowledge | ManageProject and current record visibility |
| PATCH base | project_update | ID, V, patch object, reason? string up to 1,000 characters, required and nonblank on MCP | version, changed, changedFields | empty_patch, invalid_reason, invalid_important_knowledge |
| POST /restore/preview | — | V, sourceVersion | target, changedFields, knowledge, removedPins, archived, token | ManageProject, inspect all affected records |
| POST /restore | — | ID, V, sourceVersion, token, returnArchived? boolean default false, reason? | version, changed, changedFields | stale_plan, archive_confirmation_required |
| GET /search | project_search | scope=knowledge or work, HTTP q or MCP query string, lifecycle? active (default), archived or all, Page | items, nextCursor | 1–512 characters, up to 24 terms, invalid_query |
| POST /relations | project_relation_update | ID, action object with type=add, kind=references, from={type:work,item}, to={type:knowledge,key} | changed, relationId | Both endpoints accessible |
| POST /relations | project_relation_update | ID, action={type:remove,relationId} | changed, relationId | Reference changes preserve task version |
| POST /relations/find | — | entity={type:work,item} or {type:knowledge,key}, Page | references for Work or items for Knowledge | Missing target gives resource_unavailable |

See [Project fields and restoration](PROJECT.md#edit-project), [search](SEARCH.md#matching) and [task references](WORK.md#evidence) for permissions and limits.

## Knowledge

Use lowercase ASCII keys up to 80 bytes with digits and single internal hyphens. In the table **K** is `key`, supplied only in the path for HTTP entries containing `{key}`. The archive endpoint takes the key in the body. History and archive actions are strings in `action`. For these rows the first word in the input column names the action after any key.

Action names are valid document keys. For example, GET and PATCH `/knowledge/archive` address the document named `archive`. PATCH rejects any body field named `key`, even with the same value. POST `/knowledge/archive` selects an archive action.

| HTTP under /knowledge | MCP | Input | Success | Additional checks |
|---|---|---|---|---|
| GET base | knowledge_read | view? root (default) or catalog, Page | records, total, nextCursor | No records filter |
| GET /{key} | knowledge_read | HTTP body? selector, MCP records=[{key,body?}] | record or records in request order | 1–10 distinct MCP keys, expected_1_to_10_unique_ids |
| GET /{key} | knowledge_read | K, view=parents, children or references, Page inside each MCP record | items, total, nextCursor in record | No body selector |
| GET /{key} | — | view=graph | current and neighborhood | Host projection |
| GET /{key} | — | startLine, lineCount | key, version, body | Start at 1, count 1–1,000 |
| POST base | knowledge_create | K, ID, title string, summary? string or null, body? string default empty, tags? string list, parentKeys? key list | key, version=1 | key_exists, at most 100 distinct parents |
| PATCH /{key} | knowledge_update | K, ID, V, patch, reason? string | key, version | empty_change, patch_not_found, patch_ambiguous |
| POST /{key}/link or /unlink | knowledge_link | K, ID, parentKey, V of edge, MCP action=add or remove respectively | active, edgeVersion | Add uses 0, remove uses active version, cycle rejected |
| POST /{key}/activity | knowledge_activity | K, list, Page | items, nextCursor | Newest first |
| Same | Same | K, get_revision, version, charOffset? | record, version, actorId, atMs, action, reason | For report text use textVersion. Follow record.body.nextChar |
| Same | Same | K, restore, sourceVersion, V, ID, reason? string | key, version | Restores text only. No version field |
| POST /archive | knowledge_archive | list, Page | records, total, nextCursor | Current visibility |
| Same | Same | preview, K, V | preview with records, links, removedPins, projectVersion and token | No ID, token or confirm |
| Same | Same | archive, K, V, token, ID, confirm? boolean | archivedCount | false always gives archive_declined. Multiple records require true. Changed plan gives stale_plan |
| Same | Same | restore, K, V, ID | key, version | One document, no edges or pins |
| POST /export or /{key}/export | — | representation? json_gzip (default) or json, includeDescendants? boolean default true | File containing current records and links | false requires a root |
| POST /import/preview or /{key}/import/preview | — | multipart file only, optional parent in path | planHash, creates, conflicts, unchanged | No writes, 10 MiB file limit |
| POST /import or /{key}/import | — | same file and parent, planHash, ID, resolutions? JSON array string | created, updated, unchanged, skipped, linksCreated, keys | stale_plan, resolution_required, duplicate_resolution |

See [field and patch limits](KNOWLEDGE.md#documents-and-edges), [body selectors](KNOWLEDGE.md#large-documents), [history and archives](KNOWLEDGE.md#history-and-archive) and [transfer rules](KNOWLEDGE.md#transfer). When passing a structured `body` in the query, percent-encode a JSON object starting with `{`. For a plain selector use `?body=outline`. For example, use GET `/knowledge/guide?body=%7B%22expectedVersion%22%3A1%2C%22sections%22%3A%5B%22Checks%22%5D%7D`.

Send import files as multipart field `file`. Each extra field at apply must be under 1 MiB. Pass `resolutions` as JSON text such as `[{"sourceKey":"guide","action":"rename","key":"guide-new"}]`, one allowed decision per conflict. Only rename takes a key. The CLI uses a map indexed by source key.

## Work

HTTP paths are under /work. In MCP, provide the path number as top-level `item`. All changes below require ID. Existing task changes require V except comment. Every task mutation returns item, version, status, basisVersion, outcomeVersion, cycleId, changed and result. Read the latest card after side effects. Automatic dependencies can affect other tasks. A version conflict requires a fresh read and review of the proposed action.

| HTTP | MCP | Fields and action | Result or special failure |
|---|---|---|---|
| GET base | work_find | query? literal, statuses?, priorities?, labels?, archived? false, parent?, assigneeUserId?, sort?, schedule?, Page | items, nextCursor, orderVersion, epicOrderVersion |
| GET /{item} | work_get | read? object, MCP items=[{item,read?}] | One row, or items in request order, 1–10 distinct selectors. duplicate_work_read |
| POST base | work_create | title and optional plan fields, parent? number or null, no V | Planned task. Review inherits Project when omitted |
| PATCH /{item} | work_plan | HTTP patch only alongside ID and V. MCP action={type:update,patch} | Definition changes invalidate report basis |
| POST /{item}/move | work_plan | action={parent,placement,expectedOrders}, MCP adds type=move | invalid_orders, order_conflict, work_cycle |
| POST /{item}/epic-move | work_plan | action={plannedStartDate,placement,expectedEpicOrderVersion}, MCP adds type=epic_move | not_epic, epic_order_conflict |
| POST /{item}/dependency-update | work_plan | action={operation:add or remove,dependsOn:item number}, MCP adds type=dependency | work_cycle, task_closed, automatic blockers |
| POST /{item}/activity | work_activity | action={type:progress,summary,nextStep?,materials?} | V required beside ID. Increments version |
| Same | Same | action={type:comment,body,materials?} | No version anywhere. Adds event only |
| POST /{item}/execute | work_execute | action={type:start,reason?} | Reopening requires reason. open_blockers, reason_required |
| Same | Same | action={type:report,report:{result,verification,materials?}} | Saves result.reportId with current basis |
| Same | Same | action={type:submit,report:{type:new,result,verification,materials?}} | Saves and submits for review |
| Same | Same | action={type:submit,report:{type:existing,reportId}} | Preserves historical materials. invalid_report |
| Same | Same | action={type:accept,reportId,comment?} | Accept current review only |
| Same | Same | action={type:rework,reportId,feedback} | Return for revision within cycle |
| Same | Same | action={type:complete,comment?} | review_required, unfinished_children, unmet_dependencies |
| Same | Same | action={type:withdraw_review,reason} | Withdraw pending review |
| Same | Same | action={type:return_to_plan,reason} | Return to planning |
| Same | Same | action={type:cancel,reason} | unfinished_children |
| POST /{item}/blocker | work_blocker | action={type:create,blocker,previousBlockerId?} | Returns blockerId. invalid_previous_blocker |
| Same | Same | action={type:answer,blockerId,body,resolve?} | resolve defaults to false. not_question |
| Same | Same | action={type:resolve,blockerId,resolution} | automatic_blocker. Resume explicitly |
| POST /{item}/archive | work_archive | action string archive or restore | archive_children_first, ancestor_closed |

For progress on item 1 at v3 send `{"item":1,"expectedVersion":3,"clientMutationId":"p1","action":{"type":"progress","summary":"Checked"}}`. For a comment send `{"item":1,"clientMutationId":"c1","action":{"type":"comment","body":"Ready"}}`. Remove item for the HTTP path. The stored progress event includes its previous version for verification.

See [plan fields and order counters](WORK.md#planning), [read types and filters](WORK.md#reads), [materials](WORK.md#evidence) and [blockers](WORK.md#blockers-and-activity). Send the task number once as a positive canonical decimal path segment in HTTP. For example, GET `/work/1?read=%7B%22type%22%3A%22plan%22%7D` returns the plan. A failed individual HTTP read becomes an error of that call. Batch tools can keep successful rows.

## Standalone HTTP extensions

These routes share the local project base path. Keep the owner token private. The host verifies the origin on writes and requires the current X-4dt-Build response value in the request header of the same name. Reload on stale_client. Host settings and maintenance have no MCP equivalent.

| Route | Input | Result and constraints |
|---|---|---|
| GET /overview | view? counts | Without view returns project, work, attention and knowledge. Counts returns work.counts |
| GET /activity | limit? 1–50 default 50, after? string | items and nextCursor for the combined project feed |
| GET /preferences | None | theme, language and dense. Defaults are system, ru and false |
| POST /preferences | theme=system, light or dark, language=ru or en, dense boolean | Saved preferences or preferences_unavailable |
| POST /tabs | Empty object | Single-use ticket for a second tab, expires in 10 seconds. At most 128 live tickets |
| POST /tabs/redeem | ticket string | Owner token. The ticket replaces authorization on this route only |
| POST /storage/doctor | Empty object | Integrity result for the running installation |
| POST /storage/backup | Empty object | Backup result including a newly generated file name |
| POST /storage/verify | Empty object | Verification of the last backup in this process, requires a backup |
| POST /storage/restore | Empty object | Restore the last backup into a new SQLite file. Returns file name and restored counts |

Use the exact loopback origin printed by [Standalone Web](WEB.md#local-session). Supply `Authorization: Bearer TOKEN` privately using the token from the URL fragment. Match the Host and any Origin header. Send no body on GET. For writes also send the exact Origin, one Content-Type header and the build header, and omit the query. When present, `Sec-Fetch-Site` must be `same-origin` or `none`. An early Host or origin rejection can return plain HTTP 403 before the JSON handler runs.

### Read and update locally

With a disposable Web instance on Project v1, the first request below reads the editable state. Use its version and response header in the second. Replace HOST, TOKEN and BUILD locally without logging them. The update should return `changed: true` and version 2 if the brief differed. Retry rules apply to each ID.

```http
GET /api/v1/projects/local HTTP/1.1
Host: HOST
Authorization: Bearer TOKEN
```

```http
PATCH /api/v1/projects/local HTTP/1.1
Host: HOST
Origin: http://HOST
Authorization: Bearer TOKEN
X-4dt-Build: BUILD
Content-Type: application/json

{"clientMutationId":"brief-1","expectedVersion":1,"patch":{"brief":"Check the release"}}
```

Use an HTTP client that supplies the body length. GET `/api/v1/projects/local/resume` to check the change. [Web tests](../tests/web.py) exercise the local boundary on both backends.

## Host responsibilities

The [shared router](../src/web_api/mod.rs) does not start a server. A trusted [Rust host](RUST.md#interfaces) supplies `web_api::Host` with a scoped engine, policy-aware card and graph projections and a commit function. Authenticate, authorize, enforce request limits and validate the media type before parsing. Decode raw bytes with `input::json`, use `web_api::query_params` for GET, then `web_api::route` with the method and path segments after the project base. For multipart use `web_api::import` with the tail after `knowledge`. Preserve duplicate detection. Do not inject IDs or action types before routing. Map public failures through `web_api::failure`. See [Knowledge](../src/web_api/notes.rs), [Work](../src/web_api/tasks.rs) and [local extensions](../src/web/routes.rs).
