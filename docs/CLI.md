# 4dt terminal guide

Build and install one executable with `cargo install --path . --locked` from the Core checkout. See [platform setup](BUILDING.md). These examples use a POSIX shell. In PowerShell, use `4dt.exe` and pass JSON and Markdown as UTF-8 files to avoid shell conversions.

## First session

In a new private directory without database flags or environment selectors, run these commands. The pipe supplies the document body.

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Each invocation opens Core locally. The first command creates a private `.4dt` directory, a one-line `config.toml`, `project.sqlite` and a local `.gitignore` containing `*`. That rule covers the config, database, journals and future files under the directory. It cannot protect already tracked or force-added files. Keep private data outside version control. Explicit paths and manually configured projects need their own protection. Core does not encrypt local files.

## Choose the destination before writing

1. Pass exactly one of `--sqlite PATH` and `--postgres` for an explicit selection. Relative command paths use the current directory.
2. With neither flag, set exactly one of `FOURDT_SQLITE` (a path) and `FOURDT_POSTGRES=1` to select a database in the environment.
3. Otherwise the nearest `.4dt` directory from the working directory upwards wins. A missing or broken config there stops discovery. A bad selection never falls through to a lower priority source.

`FOURDT_POSTGRES_URL` supplies credentials and connection details only. Provide it through a private process environment. See [local PostgreSQL](STORAGE.md#local-postgresql). Use a dedicated local database. To switch installations without creating anything, use `4dt --sqlite "/private/other.sqlite" project resume` or `4dt --postgres project resume`. Check the project and actor IDs. Explicit flags and environment selectors express trust directly, including for MCP and Web. Use explicit absolute paths in automation.

`project init` targets the selected flag or environment database, otherwise it works only in the current directory. Running it inside a subdirectory creates a separate local installation there. An identical initialization checks the original name and brief and keeps existing history. Other commands never initialize a project. If setup is interrupted, inspect the directory before retrying. Preserve any existing database, check it with an explicit `storage doctor` and complete the config and trust step if appropriate.

For discovery, write one of these single lines to `.4dt/config.toml` in a private directory. The supported TOML subset has one setting, no comments, escapes, interpolation or extra keys. Use forward slashes on Windows.

- `sqlite = "project.sqlite"` selects a file relative to the config directory. Absolute paths also work.
- `postgres = true` selects the URL from the private environment. For trust, specify user and port explicitly, e.g. `postgresql://fourdt@localhost:5432/fourdt_demo`. Any socket directory must have an absolute canonical path.

New automatic SQLite installations are trusted immediately. A cloned config cannot approve itself. Inspect the nearest config and database independently, then run `4dt project trust --sqlite "/absolute/verified.sqlite"` or `4dt project trust --postgres`. This checks that the selection matches the config. It never prompts. The marker in the account's private `~/.fourdt-trust` is a SHA-256 digest binding the canonical config directory to the SQLite path and file identity (device and inode on Unix, creation time on other systems), or the full PostgreSQL URL. Keep this directory and your home and environment under your own control. Never put them in the checkout. Moving a project, replacing a file or rotating credentials may require fresh trust. Removing the markers revokes automatic trust. Discovery refuses symlinked configs and SQLite paths.

Trust checks the selected destination before opening it. It does not authenticate a database server, check database contents or protect against a process changing files during a command. Use an isolated account or host when a directory can be modified by an adversary. A terminal agent with the owner's file and credential access has owner powers. MCP `project_update` still requires a reason and permits only brief, userInstructions and importantKnowledge. Local Web uses owner permissions. An embedded host supplies its own policy.

## Inspect commands and script them

```sh
4dt --help
4dt work start --help
4dt schema --json
4dt schema work create --json
4dt schema work read --json
```

Help and schemas need no project. Run `4dt work --help` to explore a group. Help and schemas list field flags in order of the original JSON field names. Each entry in `commands` describes one path, arguments, database selection, formats and the merged named-field schema in `input`. Supply required fields once. Use the listed kebab-case flags or pass a camelCase JSON object using `--input PATH` or `--input -`. Mixing disjoint fields is allowed. Positions, versions marked as separate arguments, database flags, mutation IDs and paths stay on the command line. Strings are literal text. Arrays, objects, numbers and booleans use JSON values. Use JSON input for an explicit null. Switches such as `--gzip`, `--single` and `--return-archived` take no value. Use `--field=-value` for strings starting with a dash.

`--file PATH` or `--file -` supplies the UTF-8 field named in `fileField`. For example, this is the body for Knowledge, instructions for Project update, and result for a report. Use at most one stdin reader. Text fields and JSON files have an 8 MiB input ceiling, followed by the [document](KNOWLEDGE.md#documents-and-edges), [Project](PROJECT.md#edit-project) and [task limits](WORK.md#planning). Import reads a separate transfer file. Backup, restore, verification and export need actual paths. Empty Markdown is valid, empty JSON fails. Repeated JSON keys at any depth, duplicate flags and competing field sources fail.

The default output is plain text. In `work get` and `work read`, each task card starts with its number, title, status and version before listing actions. With `--json` a successful command writes one JSON value to stdout and exits 0. A failure writes one JSON object to stderr, leaving stdout empty. Check `error.code`, `error.kind` and `error.retryable`. Usage errors exit 2 and execution errors exit 1. Batch reads can succeed with per-row string errors alongside valid rows. Use `--markdown` on `knowledge get` or a complete `knowledge revision` to write just the text, including its original final newline if present. Combining `--json` and `--markdown` in any order is a usage error, even before selecting a project. `mcp` reserves stdio for JSON-RPC. The optional `web` launcher prints a private loopback URL. Neither stream accepts output flags.

## Inspect, change and verify

After the first session, these commands illustrate a fresh task at version 1. Recheck all versions when working on existing data.

```sh
4dt knowledge outline overview --json
4dt knowledge read --records '[{"key":"overview","body":{"expectedVersion":1,"sections":[{"startLine":1,"lineCount":1}]}}]' --json
4dt project update --expected-version 1 --important-knowledge '[{"key":"overview","position":0}]'
4dt work link 1 --key overview
4dt work get 1 --json
4dt work start 1 --expected-version 1 --mutation-id review-start-1
4dt work progress 1 --expected-version 2 --summary "Checked dependencies"
4dt work comment 1 --body "Ready for review"
4dt work report 1 --expected-version 3 --result "Checked" --verification "Tests passed" --materials '[{"type":"knowledge","key":"overview"}]' --json
4dt work read --items '[{"item":1,"read":{"type":"current_report"}},{"item":1,"read":{"type":"activity","limit":5}}]' --json
```

Use `work submit existing 1 --expected-version 4 --report-id ID` with the saved report ID. The material points to the text version at save time. Read it with `knowledge revision overview --version N --markdown` using `textVersion`. A reviewer reads the submitted report and runs `work accept` or `work rework` with the report ID and current task version. Use `work submit new` to send a new report. A simple planned task with optional review can use `work complete` directly.

Use `work blocker ask` for a question, `work blocker answer` with `--resolve true` to close it with an answer, or `work blocker external` and `work blocker resolve` for an external condition. A dependency blocker clears when its prerequisite is done. Start explicitly after the final blocker clears. Use `work return-to-plan` with a reason to stop active work. Starting a closed task requires a reason and creates a new cycle. See the [Work table](HTTP.md#work) and [runnable example](../tests/cli.py).

Pass `--expected-version` from the relevant read. Task progress requires it. Comments and Work references omit it. Edge creation uses 0 and removal uses the current edge version. Moves also check the separate sibling group or epic order versions. Pass `--mutation-id` for commands with receipts. Without it, the CLI creates a UUID and returns it as `mutationId`. To recover a lost response, **save the ID before sending** and repeat only the identical operation, including versions and file contents. A changed command needs a new ID. On a version conflict read the new state and decide again. See [errors and retry](ERRORS.md).

## Pages, plans and recovery

- Pages default to 20 entries. Use a limit of 1–100 for Work lists and 1–50 for Knowledge and search, including searches scoped to Work. The same ranges apply to paged views inside batch reads. Check each row for `invalid_limit`.
- For a plain card omit `--recent-activity`. To include recent events, pass 1–10. An out-of-range count returns `invalid_activity_limit` with a hint. In `work read` this error affects only the card with the invalid `recentActivity`.
- `search QUERY` returns independent knowledge and work pages. Use `--limit` per scope, `--knowledge-after` and `--work-after` with their respective nextCursor values. Use `--scope knowledge` or `--scope work` with `--after` for one scope. Queries run separately. Keep selectors and page size unchanged during continuation. A write may invalidate cursors.
- Use `knowledge tree` for the active graph, `knowledge parents` or `knowledge children` for paged edges and `knowledge references` for incoming task links. In `knowledge read` batch up to ten distinct keys. On large responses follow [body and outline offsets](KNOWLEDGE.md#large-documents). Use `work read` with up to ten selectors for history, plans, links and reports.
- Inspect `knowledge archive preview` and use its token with `knowledge archive apply`. A cascade requires `--confirm true`. Use `project restore preview` with the current expected version and historical `--source-version`, inspect archived pins, then use `project restore apply` with the same versions and token. Only add `--return-archived` if you approve those returns. Existing text stays current.
- Use `knowledge export --file notes.gz --gzip` for current documents. Select a subtree with `--root KEY` or a single root with `--root KEY --single`. Use `knowledge import preview --file notes.gz` followed by `knowledge import apply` with the same file, optional parent, `--plan-hash` and `--resolutions PATH` for conflicts. Map each conflicting key to one allowed decision such as `{"overview":{"action":"skip"}}`. Re-preview stale plans. New documents begin at v1.
- Use [storage backup, verify and restore](STORAGE.md#back-up-verify-and-recover) for complete history. Verification ignores project discovery and rejects database flags. Restore requires an explicit destination and refuses occupied databases. Check the result with `storage doctor`.

## Command map

Read a row as `4dt` followed by the group and one listed command. Use `4dt schema` or `4dt schema <command> --json` to inspect the installed build, including positional keys, task numbers, paths and JSON inputs. For example, `4dt schema knowledge import apply --json` describes the apply step. The schema command itself is available without a project.

| Group | Commands |
| --- | --- |
| [`project`](PROJECT.md) | `get`, `history`, `init`, `restore apply`, `restore preview`, `resume`, `trust`, `update` |
| [`knowledge`](KNOWLEDGE.md) | `archive apply`, `archive list`, `archive preview`, `children`, `create`, `export`, `get`, `history`, `import apply`, `import preview`, `link`, `list`, `outline`, `parents`, `read`, `references`, `restore`, `revision`, `tree`, `unarchive`, `unlink`, `update` |
| [`work`](WORK.md) | `accept`, `archive`, `blocker answer`, `blocker ask`, `blocker external`, `blocker resolve`, `cancel`, `comment`, `complete`, `create`, `dependency`, `epic-move`, `get`, `link`, `list`, `move`, `progress`, `read`, `report`, `return-to-plan`, `rework`, `start`, `submit existing`, `submit new`, `unarchive`, `unlink`, `update`, `withdraw-review` |
| [`storage`](STORAGE.md) | `backup`, `doctor`, `reindex`, `restore`, `status`, `verify` |
| [`search`](SEARCH.md) | Pass a query and optional scope |
| [`mcp`](MCP.md) | Start stdio for the selected project |
| [`web`](WEB.md) | Serve loopback HTTP, only when built with `web` |

Check [the command definitions](../src/cli/catalog.rs), [CLI tests](../tests/cli.py) and [two independent agent paths](AI-AGENTS.md).
