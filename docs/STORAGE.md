# Storage and recovery

SQLite and PostgreSQL offer the same Project, Knowledge, Work, search, revision and recovery operations. Use SQLite for a single file or choose a dedicated local PostgreSQL database when you already operate a server. The examples use [Standalone](BUILDING.md#cli-and-mcp). A multi-project [embedded host](RUST.md#transactions) manages its own backups and journal.

## Formats

| Identifier | Meaning |
| --- | --- |
| `0.1.0` | Cargo package and program version |
| 8 | [Database schema](../src/schema.sql) for a fresh installation |
| `fourdt.project/8` | Snapshot layout reported by Core |
| `4dt-backup/1 schema=8` | Full Standalone backup header |
| `4dreamteam.knowledge-transfer/v1` | [Current documents and links](KNOWLEDGE.md#transfer) for another project |
| v1 HTTP, v1 Standalone bundle, v2 cursors | Separate [request](HTTP.md), [asset](WEB.md) and [pagination](SEARCH.md#results-and-pages) contracts |

Core checks the layout on open and refuses an incompatible database. There is no in-place upgrade or automatic move between backends. Keep the previous executable and its compatible snapshot until recovery is tested. Never edit a schema version to force an open.

## Local SQLite

Open only SQLite databases you created or received from a trusted source. A database file can contain SQL in its schema. Inspecting it with `storage doctor` already opens the file. That command checks project integrity and cannot establish the file's origin. Treat a database in a downloaded checkout as untrusted.

The [first terminal session](CLI.md#first-session) creates `.4dt/project.sqlite` and local configuration. Or use a new path with `4dt --sqlite demo.sqlite project init --name Demo` in a private directory. Initialization creates schema, project and permanent project and owner UUIDs. An identical init checks the original name and brief and retains those IDs and history. Other commands open an existing installation. A second project needs a separate database and MCP process.

An explicit path follows filesystem links, including a link before `..`. For a new database the parent directory must exist. Use an absolute path in a directory you control.

Check the [selection and trust rules](CLI.md#choose-the-destination-before-writing) before opening a checkout. Protect the database, journals, config, trust directory, credentials, temporary files and backups with local access controls. Keep them out of version control. Core does not encrypt the files. A client with owner access can read project data and may forward it elsewhere.

## Local PostgreSQL

Use a new, empty dedicated database and a role able to create the `fourdt_core` schema. Obtain `FOURDT_POSTGRES_URL` through the private environment of the process. For example, with local authentication already configured and no password in the example, run

```sh
export FOURDT_POSTGRES_URL='postgresql://fourdt@localhost:5432/fourdt_demo'
4dt --postgres project init --name Demo --brief "Plan the next release"
4dt --postgres storage status --json
4dt --postgres storage doctor --json
```

Use `4dt --postgres mcp` for a client with that private environment. The URL alone does not select PostgreSQL. `--postgres` and `--sqlite PATH` are mutually exclusive. Local loopback and Unix sockets through a `host` query parameter with an absolute directory path are supported. This build has no TLS. Keep credentials out of command lines, logs, client files and repositories.

## Back up, verify and recover

Rust owners can also use the [typed administrative reports](RUST.md#administrative-reports). Practice with disposable data first. Stop writers before the snapshot and keep them paused through cutover. A backup captures one consistent point in time. To back up a trusted project selected by the [CLI](CLI.md#choose-the-destination-before-writing), run these POSIX commands in its directory. Check that there are no external database selectors and compare the project and actor IDs with your expected installation before proceeding.

```sh
4dt storage status --json
4dt storage doctor --json
```

Choose private local storage with free space and hard link support. Verification needs room for an expanded database in a private `TMPDIR` and can take several minutes. This example creates a new directory and an independent recovery file.

<!-- recovery -->
```sh
set -eu
umask 077
out=$(mktemp -d)
4dt storage backup --file "$out/project.4dt"
4dt storage verify --file "$out/project.4dt"
4dt --sqlite "$out/recovered.sqlite" storage restore --file "$out/project.4dt"
4dt --sqlite "$out/recovered.sqlite" storage doctor --json
4dt --sqlite "$out/recovered.sqlite" storage status --json
```

1. `storage backup` validates the snapshot before publishing a new file by hard link. The gzip stream of typed JSON rows has a SHA-256 checksum. Existing files are never replaced. It preserves project and owner IDs, documents, tasks, numbers, histories, archived records, relations and replay receipts. Keep a verified copy on separate durable storage.
2. `storage verify` fully restores into temporary SQLite and performs integrity checks. It accepts no database flags and ignores discovery. Use only trusted input. A checksum cannot authenticate a file.
3. `storage restore` requires an **explicit empty destination**. Do not initialize it first. Core creates the schema, loads rows, checks integrity and commits in one transaction. Failure rolls it back but can leave an empty SQLite file.
4. Check `projectId`, actor, object totals, sample documents, history and task reports before switching clients. Update paths, recheck trust and restart clients. Avoid concurrent writes to the two copies. They share identity and have no automatic merge. For rollback reopen the matching old snapshot with its original executable. Recover later edits separately.

### Move between backends

For **SQLite to PostgreSQL**, use the SQLite backup above, point the private PostgreSQL environment at an empty database, then run the following in the same shell. Server roles and configuration are managed separately.

```sh
4dt --postgres storage restore --file "$out/project.4dt"
4dt --postgres storage doctor --json
4dt --postgres storage status --json
```

For **PostgreSQL to SQLite** create a fresh backup of the verified PostgreSQL project and restore it to another new file.

```sh
4dt --postgres storage backup --file "$out/from-pg.4dt"
4dt storage verify --file "$out/from-pg.4dt"
4dt --sqlite "$out/from-pg.sqlite" storage restore --file "$out/from-pg.4dt"
4dt --sqlite "$out/from-pg.sqlite" storage doctor --json
4dt --sqlite "$out/from-pg.sqlite" storage status --json
```

[Recovery tests](../tests/recovery.py) compare project tables across both directions. To share selected documents while keeping separate project identities, use [Knowledge export and preview](KNOWLEDGE.md#transfer).

## Diagnostics

`storage status` reports the backend, snapshot format, project identity and Work summary. Opening checks schema version, installation mode, required tables, columns and index names. `storage doctor` runs read-only consistency checks on links, cycles, versions, histories, reports, projections and search. SQLite also runs `integrity_check` and `foreign_key_check`. A failed check exits nonzero.

Preserve the original database. For a derived index mismatch only, run `4dt --sqlite /private/copy.sqlite storage reindex` on a separate copy. The [maintenance code](../src/maintenance/mod.rs) rebuilds terms, task search text and Markdown outlines and checks the result before commit. It cannot reconstruct missing primary records or [incomplete history](ERRORS.md#diagnosing-work-history).
