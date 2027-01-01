# 4DreamTeam Core changelog

## 0.1.0 - 2027-01-01

This first public release of `fourdt-core` [builds from source](docs/BUILDING.md) with Rust 1.94 or newer. Start with a fresh database. [Data formats](docs/STORAGE.md#formats) have their own versions. Core does not upgrade incompatible layouts in place.

- [Rust applications](docs/RUST.md#run-a-complete-application) can use typed reads, writes, errors and maintenance results. Hosts can define read projections, enforce scoped access and record changes in a transactional journal. [Host callbacks](docs/RUST.md#dependencies) require matching SQLx 0.9 types. The lockfiles select SQLx 0.9.1 and bundled SQLite 3.54.1.
- [Project](docs/PROJECT.md) keeps the name, brief, language, agent instructions, important Knowledge and review default in one version history. Restore previews identify archived documents that need explicit consent. Current task settings and document content remain independent.
- [Knowledge](docs/KNOWLEDGE.md) supports Markdown sections, multiple parents, revision reads, archive previews and transfer of current content. Document state versions distinguish text edits from archive transitions. Lists expose `updatedAtMs`. Archiving removes affected Project pins atomically.
- [Work](docs/WORK.md) includes assignment, dependencies, blockers, direct completion and report review. Each project numbers tasks from 1. Events record changes and cycles. Reports bind document identity, state and text version at save time. Task references open current documents.
- [Search](docs/SEARCH.md) ranks visible results across individual project areas. Resume lists recent documents alongside important documents and a task summary.
- [Storage](docs/STORAGE.md) supports SQLite and local PostgreSQL with integrity checks, reindexing, full backups and restoration to empty databases. Both backends use schema 8 and backup header `4dt-backup/1 schema=8`.
- The local [CLI](docs/CLI.md) includes trusted discovery, machine-readable schemas and the full review workflow. The same `4dt` executable serves [18 tools over stdio](docs/MCP.md#tools) for MCP 2026-07-28 only. [Agent sessions](docs/AI-AGENTS.md) can retrieve current project rules through either interface.
- Optional features provide [HTTP v1](docs/HTTP.md) handlers and a [local Web server](docs/WEB.md) with a compatible UI bundle.
- Named requests and [public errors](docs/ERRORS.md) distinguish input problems, conflicts and retries. A saved receipt retains the access requirements for an exact retry.
