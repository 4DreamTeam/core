# Knowledge

Use Markdown for the decisions a task depends on. Each document has a stable key, its own revision history and zero or more parents. A task can [reference the current document or cite an earlier revision](WORK.md#evidence).

## Documents and edges

| Field | Contract |
| --- | --- |
| `key` | 1–80 lowercase ASCII letters or digits with optional single internal hyphens. Unique in the project, including the archive. |
| `title` | One nonblank line of up to 160 characters after trimming |
| `summary` | Up to 1,000 characters. Blank becomes absent. A patch can clear it with null. |
| `body` | Markdown up to 262,144 UTF-8 bytes. Defaults to empty. |
| `tags` | Up to 50 distinct single-line values, each 1–64 characters after NFKC normalization, trimming and lowercasing. Defaults to `[]`. |
| `parentKeys` | At creation, up to 100 distinct active parents. Omit for a root. |

Use `4dt knowledge tree --json` for the active graph. In [MCP](MCP.md#tools), `knowledge_read` with `{}` lists roots. Use `{"view":"catalog"}` for all active records or `knowledge_archive` with `{"action":"list"}` for archived ones. Each list returns `updatedAtMs` matching metadata for the same version, in milliseconds since the Unix epoch. Page with `limit` 1–50 (default 20) and the previous `nextCursor` as `after`. Restart after a change to data or grants.

A child may have several parents. Cycles fail. Request `view` of `parents`, `children` or `references` in a `records` entry, with optional paging and no body selector. The last view returns incoming Work references. To change an edge use `knowledge_link` with `key` of the child, `parentKey`, `clientMutationId` and `action`. For `add` use `expectedVersion: 0`. For `remove` use the active edge's version from `parents`. Edge changes preserve content versions.

A host checks [project permissions and grants](RUST.md#host-policy). Creation needs `CreateRoot` or `CreateChild` and write access to each specified parent. Editing or restoring content needs project `Write` and document write access. Changing a link needs `Write` and `Manage` at both ends.

## Read and edit

Send the next four argument objects to a fresh Standalone [MCP session](MCP.md#connect-over-stdio). See the [HTTP table](HTTP.md#knowledge) for equivalent paths.

1. Create a document with `knowledge_create`.

<!-- knowledge-create -->
```json
{"key":"guide","title":"Release","body":"# Plan\nBuild\n## Checks\nRun tests","tags":["Release"],"clientMutationId":"doc-1"}
```

2. Ask `knowledge_read` for the outline. A record without `body` returns metadata. Use `"full"` for the text.

<!-- knowledge-outline -->
```json
{"records":[{"key":"guide","body":"outline"}]}
```

3. Read only the checks and first line with `knowledge_read`.

<!-- knowledge-section -->
```json
{"records":[{"key":"guide","body":{"expectedVersion":1,"sections":["Checks",{"startLine":1,"lineCount":1}]}}]}
```

Send 1–10 distinct keys in `records`. Split 11 keys into batches of ten and one. Rows keep their input order. Each selection has its own `expectedVersion` and 1–20 headings or ranges. A heading includes descendants. The CommonMark outline covers all six levels. Use line ranges for repeated names. Lines start at 1, `lineCount` is 1–1,000 and ranges stop at the end of the document. Adjacent or overlapping intervals merge. A missing record or invalid section count can fail [one row](ERRORS.md#safe-retries) while the others succeed.

4. Change one phrase with `knowledge_update`.

<!-- knowledge-update -->
```json
{"key":"guide","expectedVersion":1,"patch":{"bodyPatch":{"operations":[{"op":"replace","old":"Run tests","new":"Test both databases"}]}},"clientMutationId":"doc-2"}
```

A patch can replace title, summary, tags and either `body` or `bodyPatch`. Use 1–20 sequential replacements within a 262,144-byte serialized `bodyPatch`. Each `old` must occur exactly once at that step. Failure cancels the entire edit. An unchanged result fails with `empty_change`. An omitted update or revision restore `reason` becomes an empty string in HTTP and MCP. Limit it to 1,000 characters.

## Large documents

An outline page holds up to 512 headings. If `nextHeading` is present, use its value with the same version, for example `"body":{"expectedVersion":2,"headingOffset":512}`. For `titleTruncated: true` select lines instead.

For a long document, including a single long line, start at `"body":{"expectedVersion":2,"charOffset":0}`. Append each `body.content` without separators and pass `body.nextChar` as the next offset until absent. Offsets count Unicode scalar values, up to 32,768 per chunk. Each selector takes exactly one of `sections`, `headingOffset` or `charOffset`. On a row `version_conflict` discard accumulated chunks, read the new version and restart at zero. For historical `knowledge_activity` reads pass `charOffset` alongside `action: "get_revision"` and `version` and follow `record.body.nextChar`. See [response limits](MCP.md#response-limits).

## History and archive

`knowledge_activity` with `key` and `action: "list"` pages through events newest first. Use `get_revision` with `version` to read without changing state. To restore content on an active document, use `restore` with `sourceVersion`, current `expectedVersion` and a fresh `clientMutationId`. This restores document fields independently of graph edges, pins and Work. Archive transitions advance state even when the last real text revision stays the same.

To archive, call `knowledge_archive` with `{"action":"preview","key":"guide","expectedVersion":2}` after the example above. Inspect `preview.records`, `links`, `removedPins` and `projectVersion`. Descendants join the cascade only when all their active parents are included. Links crossing its boundary are removed. Check for lost inherited access. The command needs project `Write` permission and `Manage` on affected records and edge endpoints, plus `ManageProject` when removing pins.

For `action: "archive"` repeat key and version and include `preview.token` as `token` and a fresh `clientMutationId`. For one record omit `confirm` or send true. A cascade requires true. Explicit false always declines. The server checks the plan again. For `action: "restore"` supply key, archived version and a new ID. This requires project `Write` and document `Manage`. It returns a single document without reconstructing edges or [Project pins](PROJECT.md#history-and-restore). See [the graph implementation](../src/knowledge/graph.rs).

## Transfer

Use a [full backup](STORAGE.md#back-up-verify-and-recover) to preserve a project. Knowledge exchange copies current active records and the links between them. Project settings, grants, authorship history, revision dates and reasons, Work and receipts remain at the source. Export and import preview require read permission and unrestricted Knowledge visibility. Apply requires `Import` and unrestricted visibility.

Try a single-document transfer in an empty private directory. These commands explicitly select two fresh SQLite files. They also work with a local [PostgreSQL](STORAGE.md#local-postgresql) project as either endpoint.

<!-- transfer -->
```sh
4dt --sqlite source.sqlite project init --name Source
4dt --sqlite source.sqlite knowledge create guide --title Guide --body "Build"
4dt --sqlite source.sqlite knowledge update guide --expected-version 1 --body "Build and test"
4dt --sqlite source.sqlite knowledge export --root guide --single --gzip --file guide.json.gz
4dt --sqlite destination.sqlite project init --name Destination
4dt --sqlite destination.sqlite knowledge import preview --file guide.json.gz --json
```

Expect `guide` in `creates` and no conflicts. Copy `planHash` into the shell variable `hash` after reviewing the plan. Import the identical file.

<!-- transfer-apply -->
```sh
4dt --sqlite destination.sqlite knowledge import apply --file guide.json.gz --plan-hash "$hash" --mutation-id import-1 --json
4dt --sqlite destination.sqlite knowledge get guide --json
4dt --sqlite destination.sqlite knowledge import preview --file guide.json.gz --json
```

The destination has “Build and test” at v1 even though the source was at v2. The next preview lists `guide` in `unchanged`. An unchanged import leaves the version intact. Explicit overwrite keeps local history and adds one revision for changed content.

- Omit `--single` to include descendants. Omit both `--single` and `--root` to export the entire active graph. The output file must be new. For a target parent use the same `--parent KEY` on preview and apply. A change to input, actor, destination or parent requires another preview. A stale plan cannot partially apply.
- For conflicts choose one of each key's `allowedActions`. Only an active record in the same location can be overwritten. Only `rename` takes a new key. In a different example with four conflicts save this map as `resolutions.json` and add `--resolutions resolutions.json` to apply. [HTTP](HTTP.md#knowledge) uses a JSON array with `sourceKey` in each decision.

```json
{"guide":{"action":"overwrite"},"plan":{"action":"rename","key":"plan-new"},"log":{"action":"auto_suffix"},"draft":{"action":"skip"}}
```

The [transfer format](../src/knowledge/transfer.rs) is `4dreamteam.knowledge-transfer/v1`. The JSON contains `schema`, `exportedAt`, `source` (project, rootKey, includeDescendants), `records` and `links` (parentKey, childKey). Input detects gzip automatically. Limits are 10 MiB compressed, 50 MiB raw, 5,000 records and 20,000 edges. HTTP caps the uploaded file at 10 MiB even for raw JSON. Duplicate keys or links, missing endpoints and cycles fail validation.

Exports use UTC with a `+00:00` suffix and 0, 3, 6 or 9 fractional digits. Import preserves the exact `exportedAt` string. Changing it requires a new preview because it contributes to `planHash`.
