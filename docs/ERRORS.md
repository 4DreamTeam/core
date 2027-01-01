# Public errors and retry rules

Read the same object at HTTP `error`, MCP `structuredContent.error` or in a one-shot CLI `--json` failure on stderr. Rust callers receive `fourdt_core::Result<T>` in every profile and inspect `fourdt_core::Error` directly. The stable fields are a snake_case `code`, a `kind` and boolean `retryable`. For example, after a conflicting task edit the response is

```json
{"error":{"code":"version_conflict","kind":"conflict","retryable":false,"currentVersion":2,"versionTarget":"task"}}
```

MCP tool failures have `isError: true` and an identical JSON text copy. Invalid JSON-RPC frames, malformed protocol parameters and unknown tools use [JSON-RPC errors](MCP.md#tools). The CLI exits 0 on success, 1 on execution failure and 2 on usage errors. Output defaults to text. With `--json`, read one value on stdout for success or one error object on stderr for failure. The other stream stays empty. A hint or mutation ID may accompany an error. MCP and Web have separate stream contracts. See [CLI.md](CLI.md).

| HTTP | code | kind | Action |
|---|---|---|---|
| 400 | invalid_input, invalid_query, duplicate_parameter, invalid_form | invalid | Correct field names, types and combinations. Send named objects once. |
| 400 | archive_declined, cascade_confirmation_required | invalid | Stop on refusal. To authorize a cascade, review the plan and explicitly confirm. |
| 400 | archive_confirmation_required | invalid | Project restore needs consent for the full list of archived records. |
| 400 | empty_patch, invalid_reason, review_required | invalid | Supply Project fields, explain the change or use the review workflow respectively. |
| 400 | response_too_large, expected_1_to_10_unique_ids | invalid | Follow the MCP hint, split batches or page through long bodies. |
| 401 / 403 | invalid_session / permission_denied, origin_denied | access | Check the host session, rights and origin. |
| 404 | resource_unavailable | access | Missing or hidden target. No version is disclosed. |
| 409 | version_conflict | conflict | Reread the project, document, edge or task named by versionTarget. |
| 409 | order_conflict, epic_order_conflict | conflict | Refresh source and destination order or epic order. |
| 409 | invalid_cursor, stale_plan, stale_client | conflict | Restart paging, preview again or reload the host client respectively. |
| 409 | idempotency_conflict | conflict | The ID already belongs to another command. Recover original inputs. |
| 413 / 415 | request_too_large, bundle_too_large / unsupported_media_type | invalid | Reduce the request or use the required encoding. |
| 429 | rate_limited | temporary | Back off before trying again. |
| 500 | storage_error | storage | Investigate the installation. Driver text and SQL stay private. |
| 503 | storage_busy, storage_unavailable, preferences_unavailable | temporary | Wait for availability and retry unchanged. |
| CLI | untrusted_project | access | Verify the config and explicitly select the trusted database. |
| CLI | project_not_found, invalid_config, invalid_database | invalid | Check selectors or create a new local project. |
| CLI | database_unavailable, file_unavailable | storage | Check the selected installation or file path. |
| CLI | invalid_backup, unsupported_backup, backup_checksum_mismatch, restore_failed | invalid | Check the trusted source, backup header, checksum and integrity. |

## Rust applications and hosts

Propagate failures with `?` or match `err.kind()` against `fourdt_core::error::Kind` (Access, Conflict, Invalid, Temporary, Storage). Use `err.code()` to refine the decision. `err.retryable()` is true only for Temporary. For version conflicts, inspect `err.current_version()` and `err.version_target()` together. Both return None for hidden resources and idempotency conflicts. The [application example](RUST.md) needs only Core and Tokio. The [host example](../tests/consumer/src/main.rs) also uses SQLx for its own tables.

Use `Ok(false)` for a denied Policy decision. Return an error for a failed check. SQLx operations in trusted callbacks support `?`. A missing row maps to resource_unavailable, a unique violation to already_exists. Use optional queries for expected misses. Journal replay returns `Ok(None)` only for an absent receipt. Core owns commit and rollback. An error after writing effects or a receipt aborts the entire transaction. Do not issue transaction control statements or perform external side effects inside callbacks.

Use `Error::from_code("permission_denied")` for an explicit public refusal. Unknown codes fall back to invalid_request. For private errors, record diagnostics separately in a protected host log and use `.map_err(|_| fourdt_core::Error::host())?`. The resulting `is_host()` flag distinguishes this failure in Rust. The public envelope retains invalid_request with no details. Propagate existing Core errors unchanged, for example with `.inspect_err(|err| audit(err.code()))?` for local context. Formatting and the standard source chain omit private details. Never feed diagnostic strings into the code constructor.

Adapters can serialize `fourdt_core::error::Failure::from(&err)`. With web-api, use `web_api::route(...).await.unwrap_or_else(web_api::failure)` for reads and writes. Keep JSON-RPC errors, HTTP framing and CLI syntax handling in their respective adapters. For mixed Work or Knowledge responses, inspect each row separately before deciding what to request again.

## Safe retries

Only temporary errors allow an automatic retry. A field error has no receipt. A conflict requires reconciliation. Where known, `currentVersion` accompanies `versionTarget` (project, document, edge, task, order or epic_order). For a missing edge both may be absent. Add an edge with version 0. Remove it with its active version. Order errors report the first conflicting counter. When both fields are available, plain CLI stderr names the counter, shows its current version and suggests what to reread.

For an unknown outcome, retry with the original arguments and mutation ID. A successful replay returns the saved result with `replayed: true` after access checks. Reconcile conflicts before sending a new command with a new ID. The reported version may change before the next attempt.

A batch can succeed with an error in one row. For example, a stale Knowledge selection has a string `error` of `version_conflict` and the document's `version` in that row. Keep successful rows. An inaccessible record returns `resource_unavailable` without a version. A whole-result size failure or invalid key batch still has a top-level error and an MCP `hint`.

Try an exact replay and a partial failure in a fresh private directory without database selectors. The first two creates return the same item and the second has `replayed: true`. The invalid card count fails just its row with `invalid_activity_limit`. The plan remains readable.

<!-- retries -->
```sh
4dt project init --name Retry
4dt work create --title Check --mutation-id check-1 --json
4dt work create --title Check --mutation-id check-1 --json
4dt work read --items '[{"item":1,"read":{"type":"card","recentActivity":0}},{"item":1,"read":{"type":"plan"}}]' --json
```

Use [Work reads](WORK.md#reads) for missing evidence, [MCP limits](MCP.md#response-limits) for oversized results and [HTTP](HTTP.md#host-responsibilities) for failures at the host boundary. See [public error mapping](../src/error.rs).

## Diagnosing Work history

The CLI reports the failing check. A missing required version is rejected by the database. A backup containing such a row fails with `restore_failed`. For a report command, `invalid_report` means the ID or report state does not match the task. Read the card, report and latest basis changes before trying again.

| Integrity failure | What to check |
| --- | --- |
| `invalid_numbering`, `task_number_gap` | Next number and all task numbers, including the archive |
| `invalid_event`, `invalid_event_version`, `invalid_event_counters`, `incomplete_task_history` | Event identity, time, actor, sequence, counters and the final task version |
| `invalid_cycle_start`, `invalid_event_cycle`, `invalid_cycle_outcome` | Opening, closing and reopening evidence |
| `missing_report_at_version`, `invalid_report_snapshot`, `report_evidence_mismatch` | Creation event, original basis, report and Knowledge sequence boundary |
| `invalid_report_binding`, `invalid_knowledge_binding` | Document identity and state and text versions at save time |
| `invalid_review_decision`, `invalid_task_outcome` | Decision event, saved review and cycle result |
| `missing_blocker`, `invalid_blocker`, `missing_answer`, `invalid_answer`, `unmatched_history` | Missing, mismatched or extra rows. Check task, cycle, blocker ID, ordinal, author, time and content against events. |
| `invalid_blocker_resolution`, `unexpected_blocker_resolution`, `blocker_not_open`, `unresolved_blocker` | The event that cleared a blocker, including a final answer, dependency change or task cancellation. A cleared task can still await explicit resume. |
| `invalid_progress` | Check the prior version, summary and optional next step in the event. |
| `invalid_comment` | The required comment body must pass the same text checks as a new comment. |

Preserve the source and check a trusted backup with `storage verify`. Restore only into an empty destination. `storage reindex` can rebuild derived values but cannot fill missing history. A checksum detects inconsistency and does not authenticate a backup.
