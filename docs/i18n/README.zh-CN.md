<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>人与 AI 智能体共享的项目上下文、知识和任务</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">快速开始</a> ·
  <a href="#components">核心组件</a> ·
  <a href="#architecture">架构</a> ·
  <a href="#storage">数据存储</a> ·
  <a href="#integration">集成</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">文档</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <strong>简体中文</strong> · <a href="README.es.md">Español</a> · <a href="README.pt-BR.md">Português (Brasil)</a> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** 是面向人与 AI 智能体协作的 Rust 库和本地应用。它将决策、文档、任务及其变更历史保存在同一个项目中。你可以将它嵌入应用，通过命令行使用，或通过模型上下文协议（MCP）连接智能体。

## Why 4DreamTeam Core?

接手一项任务时，你需要知道团队做过哪些决定、验收时采用了哪版需求，以及还有哪些工作尚未完成。Core 将这些信息保存在项目中。即使无法查看之前的聊天记录，新成员或智能体也能追溯决策并找到相关文档版本。

## Components

| 组件 | 功能 | 文档 (EN) | 源码入口 |
| :--- | :--- | :--- | :--- |
| **Project** | 项目名称、简介、语言、智能体指令、重要文档和设置共用一份版本历史。 | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | 管理 Markdown 文档、章节、链接、权限、修订记录和归档，支持导入与导出。 | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | 管理任务、子任务、依赖关系、阻塞问题、验收标准、报告和审核。 | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | 支持短语搜索、拼写容错和英语及俄语词干提取。只返回有权读取的文档和任务。 | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | 项目文件、诊断、备份与恢复。 | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | 供人和智能体使用的本地命令。 | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 通过 stdio 提供 18 个工具（2026-07-28）。 | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | 共享的 Axum 处理程序。 | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | 本地应用与嵌入式集成。 | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | 加载 UI 资源包的本地回环服务器。 | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

假设团队正在开发将发票导出为 CSV 的功能。规范的第 3 版规定了必填列及其顺序。

1. **开发者** 将任务与规范关联，并设定验收标准。
2. **智能体** 调用 `project_resume` 获取上下文，打开任务并阅读相关章节。
3. **执行者** 提交测试结果和规范供审核。Core 在保存报告时记录文档版本。
4. **审核者** 验收通过。随后团队在规范中增加了一列。

| 打开规范的位置 | 具有读取权限的成员看到的内容 |
| :--- | :--- |
| 任务 | **v4** — 下一次修改所依据的最新需求 |
| 已验收的报告 | **v3** — 保存报告时记录的需求 |

日常任务可以直接完成。需要审核时，可为单项任务启用强制审核，或将其设为项目中新任务的默认选项。

[运行示例 (EN)](../WORK.md#evidence)

## Architecture

CLI、MCP、HTTP 和 Rust 应用调用相同的核心操作。宿主应用选择项目并提供调用者的权限，核心引擎据此检查命令。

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
<summary><strong>在源码中跟踪一条命令</strong></summary>

| 步骤 | 源码位置 |
| :--- | :--- |
| 接收 CLI、MCP 或 HTTP 请求 | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| 验证输入参数 | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| 应用宿主的访问策略 | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| 执行命令并保存结果 | [`src/transaction.rs`](../../src/transaction.rs) |
| 更新搜索索引 | [`src/search/index.rs`](../../src/search/index.rs) |
| 检查存储或恢复项目 | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

如果任务无法完成，可以从 [`src/work/rules.rs`](../../src/work/rules.rs) 开始排查。任务卡片和完成命令使用同一套规则。

</details>

## Storage

选择项目数据的存储位置。

- **SQLite** — 使用单个本地文件。Core 内置 SQLite，无需单独部署服务器。
- **PostgreSQL** — 使用现有服务器上的独立数据库。本地 `4dt` 通过 localhost 或 Unix 套接字连接。

两种后端提供相同的项目、文档和任务操作，均支持历史记录、并发控制、搜索、诊断和恢复。

### SQLite ↔ PostgreSQL

统一的备份格式支持**双向迁移**。可以从本地文件迁至 PostgreSQL，之后再恢复到新的 SQLite 文件。项目标识符、任务编号、链接、归档记录及历史均会保留。

暂停写入，用 `4dt storage backup` 创建快照，用 `4dt storage verify` 验证，再用 `4dt storage restore` 恢复到空存储。切换客户端前运行 `4dt storage doctor` 并核对数据。

[`tests/recovery.py`](../../tests/recovery.py) 中的测试会执行 **SQLite → PostgreSQL → SQLite** 往返迁移，并逐表比较迁移前后的数据。

> [!TIP]
> 要把部分文档交给其他项目，请使用 Knowledge 导出功能。它传递当前内容和链接，新文档从版本 1 开始。要保留整个项目的历史，请使用完整备份。

## Design Principles

**Single Source of Truth** · 任务卡片显示的可用操作与命令执行时的判断共用同一套规则。

**Explicit Contracts** · 每个参数只有一个来源。Core 拒绝未知字段和相互矛盾的输入。

**Host-Controlled Access** · 宿主确定调用者身份及项目。读取历史版本也受当前权限限制。

**Optimistic Concurrency** · 版本冲突时会保留他人的修改。重新读取当前状态后再决定如何处理。

**Safe Retries** · 若响应丢失，用相同的 `clientMutationId` 重发完全相同的命令。变更只会生效一次。

**Transactional Integrity** · 数据、历史和索引更新在同一事务中提交或回滚。

**Versioned History** · 任务链接指向当前文档。报告保留文档标识符和版本。

**Storage Independence** · 切换数据库时，数据模型和操作约定保持不变。将应用连接到恢复后的项目即可。

**Embeddable Core** · 使用该库无需 Web 界面、云服务或指定的 AI 服务商。

**Interface Parity** · 人和智能体都可以在各自权限范围内，通过任一受支持的接口完成相同的工作流程。管理权限和宿主功能可能不同。

**Agent Instructions** · 仓库中的指令告诉智能体如何连接项目。项目中的指令告诉智能体如何开展工作。

**Behavioral Testing** · 每个测试都验证产品的一项现行要求。违反该要求时，测试会失败。只要实现方式的变更不影响该要求，测试就会继续通过。

## Integration

Cargo 包名为 `fourdt-core`，在 Rust 中以 `fourdt_core` 导入。可执行文件名为 `4dt`。

| 目标 | Cargo 选项 | 功能 |
| :--- | :--- | :--- |
| 嵌入 Core | `--no-default-features` | Rust API、存储、业务操作和完整性检查 |
| 连接本地智能体 | 默认 | CLI 和通过 stdio 提供的 18 个 MCP 工具 |
| 为服务添加 HTTP API | `--no-default-features --features web-api` | 共享的 Axum 处理程序和宿主接口 |
| 运行本地 Web 应用 | `--features web` | HTTP 服务器及构建时提供的兼容 UI 资源包 |

[运行 Rust 示例 (EN)](../RUST.md#run-a-complete-application)，体验本地应用或采用自定义访问策略的宿主应用。

## Getting Started

[在 Linux、macOS 和 Windows 上构建](../BUILDING.md) (EN)

Core 0.1.0 从源码构建。请安装稳定版 Rust、Cargo、C 编译器和本机构建工具。在 Linux 或 macOS 上，从 Core 根目录安装 CLI 并新建私有目录。请确保 Cargo 的 bin 目录已加入 PATH。如果命令失败，请停止操作。

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

CLI 无需服务器、UI、云账户或 MCP。确认 `4dt --version` 输出 `4dt 0.1.0`。请在新目录中执行以下命令，并确保未设置 `FOURDT_SQLITE` 和 `FOURDT_POSTGRES`，以便示例[使用独立的数据库](../CLI.md#choose-the-destination-before-writing)。

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

将创建项目 `My Application`、文档 `overview` 和处于计划状态的任务 1。数据库位于 `.4dt/project.sqlite`。Windows 用户请参阅构建说明。本示例已在 Linux x86-64 上验证。

## Working with AI Agents

请在仓库的 `AGENTS.md` 中选用以下一种连接方式。每种方式均可独立使用。

**[CLI (EN)](../CLI.md)**

```markdown
本项目通过 CLI 使用 4DreamTeam Core。
新会话开始时，运行 `4dt project resume --json`。
核对项目身份，阅读项目上下文和智能体指令。
需要查看命令参数时，使用 `4dt schema <command> --json`。
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
本项目通过 MCP 使用 4DreamTeam Core。
新会话开始时，调用 `project_resume`，无需参数。
核对项目身份，阅读项目上下文和智能体指令。
```

核对 `projectId`，阅读 `brief`、`userInstructions` 和 `importantKnowledge`。只查看相关的参数定义和文档章节。项目所有者在 Project 中设定规则。获取上下文不会自动启动任务。

在新会话中，智能体从同一项目读取更新后的指令，无需修改连接文件。 [试用双会话示例 (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> 能使用所有者凭据的终端拥有所有者权限。在 Standalone MCP 中，`project_update` 仅允许修改 `brief`、`userInstructions` 和 `importantKnowledge`，且必须说明原因。请遵守访问限制，只连接可信客户端。Core 不会加密数据库文件或备份。

## Documentation

技术文档使用英语。

| 文档 | 内容 |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | 源码构建与请求流程 |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | 项目上下文、文档与任务 |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | 搜索、存储与恢复 |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | 终端、stdio 与智能体会话 |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP、嵌入和本地 Web |
| [`ERRORS.md`](../ERRORS.md) | 错误、冲突与重试 |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | 参与开发和私下报告安全问题 |
| [`CHANGELOG.md`](../../CHANGELOG.md) | 版本记录 |

## Contributing

欢迎提交修复、测试、文档和新功能的拉取请求。修复问题时请附上复现示例。所有变更均需审核后才能合并。

## License

4DreamTeam Core 的源码、文档、示例和测试采用 [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0) 许可。各依赖项保留其原有许可证。

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
