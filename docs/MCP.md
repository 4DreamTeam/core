# Standalone MCP over stdio

Use the default [4dt build](BUILDING.md#cli-and-mcp) with an initialized database. The program serves one local project. Start a separate process for another database. For local PostgreSQL use [the private environment](STORAGE.md#local-postgresql) and arguments `["--postgres","mcp"]`.

## Connect over stdio

Core 0.1.0 supports **[MCP 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28) only**. Choose a trusted client that supports this revision over local stdio. A client that requires `initialize` cannot connect. Use the [CLI](CLI.md) if your client has no support for this revision.

The MCP client launches `4dt` as a child process and exchanges JSON-RPC over stdin and stdout. Running `mcp` by hand waits for input. There is no HTTP listener. The client acts as the owner within the MCP tool boundaries and may forward tool results to its provider. Protect the directory and backups, which Core does not encrypt.

If you followed the [README quick start](../README.md#getting-started), run these commands from `$HOME/my-4dt-demo` to find the installed executable and the database for the same project.

```sh
command -v 4dt
printf '%s\n' "$PWD/.4dt/project.sqlite"
```

If you created the project with [BUILDING.md](BUILDING.md#reopen-a-project), use the two paths printed there. In either case, replace both sample paths below with your absolute paths.

These examples use `mcp_servers` in TOML. Literal strings preserve backslashes. Do not put shell variables or extra quotes inside the values. For other client formats, use the same command and three separate arguments.

```toml
[mcp_servers.fourdt]
command = '/home/alex/core/target/release/4dt'
args = ['--sqlite', '/home/alex/.local/share/4dt/demo.sqlite', 'mcp']
```

Windows example

```toml
[mcp_servers.fourdt]
command = 'C:\Users\Alex\core\target\release\4dt.exe'
args = ['--sqlite', 'C:\Users\Alex\AppData\Local\4dt\demo.sqlite', 'mcp']
```

Restart the connection. The client can check `server/discover` for the supported version and instructions. `tools/list` should return [18 tools](#tools). Call `project_resume` with `{}` and compare the project and owner IDs with `storage status`.

To test persistence, send these [tool arguments](HTTP.md) in order. Use fresh mutation IDs for new writes. Reuse an ID only for an identical retry. In `work_get`, use the item number returned by `work_create`. The table assumes an empty project. The README quick start already created item 1, so the next task is item 2.

| Tool | Arguments |
| --- | --- |
| `knowledge_create` | `{"key":"checklist","title":"Checklist","body":"Run tests","clientMutationId":"demo-doc-1"}` |
| `work_create` | `{"title":"Check release","clientMutationId":"demo-task-1"}` |
| `knowledge_read` | `{"records":[{"key":"checklist","body":"full"}]}` |
| `work_get` | `{"items":[{"item":1}]}` |

Check `records[0].body.content` and `items[0].card.title` against the inputs. Both records start at version 1. Stop the child process, reconnect to the same file and repeat `project_resume` and the two reads. Check that IDs, contents and versions match, then run `storage doctor` again.

## Tools

Send one UTF-8 JSON-RPC message per line. Each request carries its own `params._meta` with `io.modelcontextprotocol/protocolVersion` and `io.modelcontextprotocol/clientCapabilities`. Include `io.modelcontextprotocol/clientInfo` to identify the client. The following messages can each be the first request on a new connection.

<!-- mcp-stdio -->
```jsonl
{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"demo","version":"1"}}}}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"demo","version":"1"}}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"demo","version":"1"}},"name":"project_resume","arguments":{}}}
```

Discovery returns `supportedVersions`, capabilities, instructions and server identity in `result._meta["io.modelcontextprotocol/serverInfo"]`. The catalog fits on one page. Both discovery and listing use `ttlMs: 0` and `cacheScope: "private"`. Core returns `resultType: "complete"` on results, including tool failures. Match replies by JSON-RPC `id`. Use a separate `clientMutationId` inside the tool arguments for [safe retries](ERRORS.md#safe-retries).

An unsupported protocol version returns JSON-RPC error `-32022` with `data.supported`. Missing required metadata returns `-32602`. Legacy `initialize` and `ping` requests return `-32601`. No `notifications/initialized` message is needed.

No tool takes a project or actor ID. Check the returned identity before any change. Each link below leads to a shared action table with separate HTTP and MCP arguments. A dash in the MCP column means the operation has no Standalone tool.

| Tool | Named arguments and purpose |
| --- | --- |
| `project_resume` | Empty object for the [summary](PROJECT.md#resume) or `{"view":"project"}` for editable fields |
| `project_update` | `patch`, nonblank `reason`, `expectedVersion` and `clientMutationId`. Only [three fields](PROJECT.md#edit-project) are writable. |
| `project_search` | [Scope and query](SEARCH.md#try-it), optional lifecycle and page |
| `project_relation_update` | [Add or remove a reference](HTTP.md#project-and-references) by action object and mutation ID |
| `knowledge_create` | Key, title, mutation ID and optional [document fields](KNOWLEDGE.md#documents-and-edges) |
| `knowledge_read` | List roots or catalog, or read [1–10 distinct keys](KNOWLEDGE.md#read-and-edit) with independent selectors |
| `knowledge_update` | Key, patch, expected document version, mutation ID and optional reason |
| `knowledge_link` | Child key, parentKey, add or remove action, [edge version](KNOWLEDGE.md#documents-and-edges) and mutation ID |
| `knowledge_activity` | Key and [list, get_revision or restore](HTTP.md#knowledge) arguments |
| `knowledge_archive` | [List, preview, archive or restore](KNOWLEDGE.md#history-and-archive) |
| `work_find` | [Filters and page](WORK.md#reads), all optional |
| `work_get` | `items` with [1–10 selectors](WORK.md#reads) |
| `work_create` | Title, mutation ID and optional [plan fields](WORK.md#planning) |
| `work_plan` | [Update, move, epic_move or dependency](HTTP.md#work) |
| `work_execute` | [Start, report, submit, review decisions and closure](WORK.md#review) |
| `work_blocker` | [Create, answer or resolve](WORK.md#blockers-and-activity) |
| `work_activity` | [Progress or comment](WORK.md#blockers-and-activity) |
| `work_archive` | Archive or restore as a string action |

For the five task changes after `work_create` supply top-level `item`, `clientMutationId` and `expectedVersion` plus `action`. Omit the version for a comment. The [exact fields, actions and returned values](HTTP.md#work) are shared with the local handlers except where the path supplies a value. For mutations choose an ID before sending and [reuse it only for identical retries](ERRORS.md#safe-retries).

The client can read and change data via these tools. Project administration, full backups and document exchange are outside this catalog. Do not give an untrusted process owner credentials. [Working with agents](AI-AGENTS.md) demonstrates an independent session.

## Response limits

Protocol errors such as an unknown tool use a JSON-RPC error. For a known tool check `result.isError` and read `result.structuredContent`. The first text item is a JSON copy of the same value. Inspect each row in a successful batch for a string `error`. Keep successful rows.

Core limits compact UTF-8 JSON for the complete structured result to 512 KiB (524,288 bytes), including escaped characters and field names, before adding the text copy and JSON-RPC wrapper. A larger response returns `isError: true` with `structuredContent.error.code` equal to `response_too_large` and a hint. Reduce the batch or page size or follow [body and outline offsets](KNOWLEDGE.md#large-documents). Shared Knowledge and Work readers also check serialized items during assembly on paths using them. The final MCP check is specific to this transport.

See [transport code](../src/mcp/transport.rs), [executable requests](../tests/public_api.py) and [errors](ERRORS.md).
