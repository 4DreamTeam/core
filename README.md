<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/header-dark.png">
    <img src=".github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Shared project context, knowledge and tasks for people and AI agents</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Quick start</a> ·
  <a href="#components">Components</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#storage">Storage</a> ·
  <a href="#integration">Integration</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <strong>English</strong> · <a href="docs/i18n/README.zh-CN.md">简体中文</a> · <a href="docs/i18n/README.es.md">Español</a> · <a href="docs/i18n/README.pt-BR.md">Português (Brasil)</a> · <a href="docs/i18n/README.ja.md">日本語</a> · <a href="docs/i18n/README.de.md">Deutsch</a> · <a href="docs/i18n/README.fr.md">Français</a> · <a href="docs/i18n/README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** is a Rust library and a local application for teams working with AI agents. It keeps decisions, documents and tasks together with their history. Embed it in your application, run the CLI or connect an agent through the Model Context Protocol (MCP).

## Why 4DreamTeam Core?

When someone picks up a task, they need to know what the team decided, which requirements applied when the work was accepted and what remains open. Core keeps those answers in the project. A new contributor or agent can follow the decisions back to the relevant document revision without access to earlier chats.

## Components

| Component | Responsibility | Documentation (EN) | Source |
| :--- | :--- | :--- | :--- |
| **Project** | Project name, brief, language, agent instructions, important documents and settings share a single revision history. | [`PROJECT.md`](docs/PROJECT.md) | [`src/project.rs`](src/project.rs) |
| **Knowledge** | Markdown documents, sections, links, permissions, revisions, archiving, import and export. | [`KNOWLEDGE.md`](docs/KNOWLEDGE.md) | [`src/knowledge/mod.rs`](src/knowledge/mod.rs) |
| **Work** | Tasks, subtasks, dependencies, blockers, acceptance criteria, reports and reviews. | [`WORK.md`](docs/WORK.md) | [`src/work/mod.rs`](src/work/mod.rs) |
| **Search** | Phrase search, typo handling and stemming for English and Russian. Results only include documents and tasks the caller can read. | [`SEARCH.md`](docs/SEARCH.md) | [`src/search/mod.rs`](src/search/mod.rs) |
| **Storage** | Project files, checks, backups and recovery. | [`STORAGE.md`](docs/STORAGE.md) | [`src/storage.rs`](src/storage.rs) |
| **CLI** | Local commands for people and agents. | [`CLI.md`](docs/CLI.md) | [`src/cli/mod.rs`](src/cli/mod.rs) |
| **MCP** | 18 tools over stdio (2026-07-28). | [`MCP.md`](docs/MCP.md) | [`src/mcp.rs`](src/mcp.rs) |
| **HTTP** | Shared Axum handlers. | [`HTTP.md`](docs/HTTP.md) | [`src/web_api/mod.rs`](src/web_api/mod.rs) |
| **Rust** | Local and embedded applications. | [`RUST.md`](docs/RUST.md) | [`src/lib.rs`](src/lib.rs) |
| **Web** | Loopback server with a UI bundle. | [`WEB.md`](docs/WEB.md) | [`src/web/mod.rs`](src/web/mod.rs) |

## How it works

A team is adding CSV export for invoices. Revision 3 of the specification defines the required columns and their order.

1. A **developer** links the task to the specification and sets acceptance criteria.
2. An **agent** calls `project_resume`, opens the task and reads the relevant section.
3. The **assignee** submits test results and the specification for review. Core records the document revision when the report is saved.
4. The **reviewer** accepts the work. Later, the team adds a column to the specification.

| Open the specification from | What a reader with access sees |
| :--- | :--- |
| The task | **v4** — current requirements for the next change |
| The accepted report | **v3** — requirements recorded with the report |

Complete routine tasks directly. For work that needs a second pair of eyes, require review on a task or make it the default for new tasks.

[Run the example (EN)](docs/WORK.md#evidence)

## Architecture

The CLI, MCP and HTTP handlers use the same core operations as a Rust application. The host selects the project and supplies the caller’s permissions. The engine checks commands in that context.

```mermaid
flowchart LR
    CLI["CLI"] --> E
    MCP["MCP · stdio"] --> E
    HTTP["HTTP API"] --> E
    APP["Rust API"] --> E
    E["Engine"] --> P["Project"]
    E --> K["Knowledge"]
    E --> W["Work"]
    E --> S["Search"]
    P --> DB["Storage · SQLx"]
    K --> DB
    W --> DB
    S --> DB
    DB --> SQ[("SQLite")]
    DB --> PG[("PostgreSQL")]
```

<details>
<summary><strong>Trace a command through the source</strong></summary>

| Step | Where to look |
| :--- | :--- |
| Receive a CLI, MCP or HTTP request | [`src/main.rs`](src/main.rs), [`src/cli/`](src/cli), [`src/mcp.rs`](src/mcp.rs), [`src/web_api/`](src/web_api) |
| Validate the input | [`src/input.rs`](src/input.rs), [`src/contracts.rs`](src/contracts.rs) |
| Apply the host’s access policy | [`src/host.rs`](src/host.rs), [`src/lib.rs`](src/lib.rs) |
| Run the command and save its result | [`src/transaction.rs`](src/transaction.rs) |
| Update the search index | [`src/search/index.rs`](src/search/index.rs) |
| Check storage or restore a project | [`src/storage.rs`](src/storage.rs), [`src/schema.sql`](src/schema.sql), [`src/maintenance/`](src/maintenance) |

To find out why a task cannot be completed, start with [`src/work/rules.rs`](src/work/rules.rs). The task card and the completion command use the same rules.

</details>

## Storage

Choose where your project lives.

- **SQLite** — A local file. Core bundles SQLite, so you can start without a database server.
- **PostgreSQL** — A dedicated database on an existing server. The local `4dt` process connects through localhost or a Unix socket.

Both backends offer the same project, document and task operations, including history, concurrency checks, search, diagnostics and recovery.

### SQLite ↔ PostgreSQL

One backup format lets you move a project **in either direction**. Start with a file, move to PostgreSQL and restore to a fresh SQLite file later. IDs, task numbers, links, archived records and history travel with the project.

Pause writes, take a snapshot with `4dt storage backup`, check it with `4dt storage verify` and run `4dt storage restore` against an empty destination. Run `4dt storage doctor` and compare the restored data before switching clients.

The round-trip test in [`tests/recovery.py`](tests/recovery.py) compares every table before and after **SQLite → PostgreSQL → SQLite**.

> [!TIP]
> Use Knowledge export to share selected documents. It transfers current content and links. New documents start at version 1. Use a full backup to preserve project history.

## Design Principles

**Single Source of Truth** · The same rule determines what a task card offers and what the command accepts.

**Explicit Contracts** · Each argument has one source. Core rejects unknown fields and conflicting inputs.

**Host-Controlled Access** · The host identifies the caller and project. Current permissions also apply to past revisions.

**Optimistic Concurrency** · A version conflict preserves the other writer’s changes. Read the current state before deciding how to retry.

**Safe Retries** · If a reply is lost, repeat the identical command with the same `clientMutationId`. The change is applied only once.

**Transactional Integrity** · Data, history and index updates commit or roll back together.

**Versioned History** · Task links resolve to live documents. Report materials retain the document ID and revision.

**Storage Independence** · Moving between backends preserves the data model and operation contracts. Point the application at the restored project.

**Embeddable Core** · The library works without a web interface, a cloud service or a particular AI provider.

**Interface Parity** · People and agents can follow the same working cycle through any supported interface within their permissions. Administration and host features can differ.

**Agent Instructions** · Repository instructions tell agents how to connect to the project. Project instructions tell them how to work in it.

**Behavioral Testing** · Each test protects a current product requirement. It catches violations and keeps passing when the implementation changes without affecting that requirement.

## Integration

The Cargo package is `fourdt-core`. Import it as `fourdt_core` in Rust or run the `4dt` executable.

| Goal | Cargo options | Includes |
| :--- | :--- | :--- |
| Embed Core | `--no-default-features` | Rust API, storage, domain operations and integrity checks |
| Connect a local agent | Default | CLI and 18 MCP tools over stdio |
| Serve HTTP from your application | `--no-default-features --features web-api` | Shared Axum handlers and host interface |
| Run the local web app | `--features web` | HTTP server and a compatible UI bundle supplied at build time |

[Run the Rust examples (EN)](docs/RUST.md#run-a-complete-application) to try a local app or a host with its own access policy.

## Getting Started

[Build on Linux, macOS or Windows](docs/BUILDING.md) (EN)

Core 0.1.0 builds from source. Install stable Rust, Cargo, a C compiler and native build tools. From the Core root on Linux or macOS, install the CLI and create a new private directory. Ensure Cargo's bin directory is on your PATH. Stop if any command fails.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

The CLI runs without a server, UI, cloud account or MCP. Check that `4dt --version` prints `4dt 0.1.0`. In the new directory, leave `FOURDT_SQLITE` and `FOURDT_POSTGRES` unset so the demo [uses its own database](docs/CLI.md#choose-the-destination-before-writing).

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Expect project `My Application`, document `overview` and planned task 1. The database lives in `.4dt/project.sqlite`. Check the build instructions for Windows. The walkthrough was tested on Linux x86-64.

## Working with AI Agents

Choose one connection for `AGENTS.md` in your repository. Either works on its own.

**[CLI (EN)](docs/CLI.md)**

```markdown
This project uses 4DreamTeam Core through the CLI.
At the start of a new session, run `4dt project resume --json`.
Check the project identity and read its context and agent instructions.
Use `4dt schema <command> --json` when you need a command's arguments.
```

**[MCP Standalone · 2026-07-28 (EN)](docs/MCP.md#connect-over-stdio)**

```markdown
This project uses 4DreamTeam Core through MCP.
At the start of a new session, call `project_resume` with no arguments.
Check the project identity and read its context and agent instructions.
```

Check `projectId` and read `brief`, `userInstructions` and `importantKnowledge`. Consult just the relevant schemas and document sections. The owner sets the rules in Project. Resume does not start a task.

In a new session the agent reads the updated instructions from the same project without editing the connection file. [Try the two sessions (EN)](docs/AI-AGENTS.md#first-session)

> [!IMPORTANT]
> A terminal with owner credentials has owner access. Standalone MCP limits `project_update` to `brief`, `userInstructions` and `importantKnowledge` and requires a reason. Respect denials. Trust only authorized clients. Core does not encrypt database files or backups.

## Documentation

Technical documentation is in English.

| Document | Contents |
| :--- | :--- |
| [`BUILDING.md`](docs/BUILDING.md) · [`ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Source build and request flow |
| [`PROJECT.md`](docs/PROJECT.md) · [`KNOWLEDGE.md`](docs/KNOWLEDGE.md) · [`WORK.md`](docs/WORK.md) | Project context, documents and tasks |
| [`SEARCH.md`](docs/SEARCH.md) · [`STORAGE.md`](docs/STORAGE.md) | Search, storage and recovery |
| [`CLI.md`](docs/CLI.md) · [`MCP.md`](docs/MCP.md) · [`AI-AGENTS.md`](docs/AI-AGENTS.md) | Terminal, stdio and agent sessions |
| [`HTTP.md`](docs/HTTP.md) · [`RUST.md`](docs/RUST.md) · [`WEB.md`](docs/WEB.md) | HTTP, embedding and local Web |
| [`ERRORS.md`](docs/ERRORS.md) | Errors, conflicts and retries |
| [`CONTRIBUTING.md`](.github/CONTRIBUTING.md) · [`SECURITY.md`](.github/SECURITY.md) | Contributions and private security reports |
| [`CHANGELOG.md`](CHANGELOG.md) | Release history |

## Contributing

We welcome pull requests for fixes, tests, documentation and new features. Include a reproducer with bug fixes. Every change goes through review before merging.

## License

The 4DreamTeam Core source, documentation, examples and tests are licensed under the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Dependencies retain their own licenses.

[LICENSE](LICENSE) · [NOTICE](NOTICE)

Copyright 2026 4DreamTeam contributors
