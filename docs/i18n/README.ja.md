<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>人と AI エージェントが共有するプロジェクトの背景情報、ナレッジ、タスク</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">クイックスタート</a> ·
  <a href="#components">構成要素</a> ·
  <a href="#architecture">アーキテクチャ</a> ·
  <a href="#storage">ストレージ</a> ·
  <a href="#integration">組み込み</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">ドキュメント</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.es.md">Español</a> · <a href="README.pt-BR.md">Português (Brasil)</a> · <strong>日本語</strong> · <a href="README.de.md">Deutsch</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** は、人と AI エージェントが共同で作業するための Rust ライブラリ兼ローカルアプリケーションです。決定事項、文書、タスクを変更履歴とともに管理します。アプリへの組み込み、CLI での操作、Model Context Protocol（MCP）によるエージェント接続に対応しています。

## Why 4DreamTeam Core?

作業を引き継ぐ際には、決定済みの事項、承認時の要件、残っている作業を把握する必要があります。Core はこれらの情報をプロジェクトに保存します。過去のチャットを参照できなくても、新しい担当者やエージェントは判断の経緯をたどり、該当する版の文書を開けます。

## Components

| 構成要素 | 役割 | ドキュメント (EN) | ソース |
| :--- | :--- | :--- | :--- |
| **Project** | プロジェクト名、概要、言語、エージェントへの指示、重要文書、設定を一つの履歴で管理します。 | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Markdown 文書、セクション、リンク、権限、改訂履歴、アーカイブ、インポートとエクスポートを扱います。 | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | タスク、サブタスク、依存関係、阻害要因、受け入れ基準、報告書、レビューを管理します。 | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | フレーズ検索、入力ミスの補正、英語とロシア語の語幹処理に対応し、閲覧可能な文書とタスクだけを返します。 | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | プロジェクトファイル、診断、バックアップ、復元。 | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | 人とエージェントが使うローカルコマンド。 | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | stdio 経由の 18 個のツール（2026-07-28）。 | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | 共通の Axum ハンドラー。 | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | ローカルアプリと他のアプリへの組み込み。 | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | UI バンドルを使うループバックサーバー。 | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

請求書を CSV に出力する機能を開発する例です。仕様書の第 3 版で必須の列とその順序が定められています。

1. **開発者** がタスクに仕様書を関連付け、受け入れ基準を設定します。
2. **エージェント** が `project_resume` を呼び出し、タスクを開いて必要な箇所を読みます。
3. **担当者** がテスト結果と仕様書を添えてレビューを依頼します。Core は報告書を保存した時点の文書の版を記録します。
4. **レビュアー** が成果を承認します。その後、チームが仕様書に列を追加します。

| 仕様書を開く場所 | 閲覧権限がある人に表示される内容 |
| :--- | :--- |
| タスク | **v4** — 次の変更に適用する最新要件 |
| 承認済みの報告書 | **v3** — 報告書に記録された要件 |

日常的なタスクはそのまま完了できます。レビューを必須にする場合は、個々のタスクまたはプロジェクトの新規タスクの既定値として設定します。

[例を実行する (EN)](../WORK.md#evidence)

## Architecture

CLI、MCP、HTTP は Rust アプリと同じコア機能を呼び出します。ホストがプロジェクトと呼び出し元の権限を指定し、エンジンがその条件でコマンドを検証します。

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
<summary><strong>ソースコードでコマンドの流れを追う</strong></summary>

| 処理 | 参照先 |
| :--- | :--- |
| CLI、MCP、HTTP のリクエストを受信 | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| 入力を検証 | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| ホストのアクセス方針を適用 | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| コマンドを実行して結果を保存 | [`src/transaction.rs`](../../src/transaction.rs) |
| 検索インデックスを更新 | [`src/search/index.rs`](../../src/search/index.rs) |
| ストレージを検査、またはプロジェクトを復元 | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

タスクを完了できない場合は [`src/work/rules.rs`](../../src/work/rules.rs) を確認してください。タスクカードの表示と完了コマンドには同じ規則が適用されます。

</details>

## Storage

プロジェクトの保存先を選べます。

- **SQLite** — ローカルの単一ファイルに保存します。SQLite は組み込み済みで、別途サーバーを用意する必要はありません。
- **PostgreSQL** — 既存のサーバー上に専用データベースを用意します。ローカルの `4dt` は localhost または Unix ソケットで接続します。

どちらでもプロジェクト、文書、タスクに同じ操作を行えます。履歴、同時更新の制御、検索、診断、復元も共通です。

### SQLite ↔ PostgreSQL

共通のバックアップ形式で**双方向に移行**できます。ローカルファイルから PostgreSQL に移し、後で新しい SQLite ファイルに戻せます。ID、タスク番号、リンク、アーカイブ、履歴は保持されます。

書き込みを停止し、`4dt storage backup` でスナップショットを作成します。`4dt storage verify` で検証し、空の保存先に `4dt storage restore` で復元します。クライアントを切り替える前に `4dt storage doctor` を実行し、データを照合してください。

[`tests/recovery.py`](../../tests/recovery.py) では **SQLite → PostgreSQL → SQLite** と往復し、移行前後ですべてのテーブルの内容を比較します。

> [!TIP]
> 文書の共有には Knowledge のエクスポートを使います。現在の内容とリンクが移り、新規文書の履歴はバージョン 1 から始まります。プロジェクトの履歴を残すには完全バックアップを使ってください。

## Design Principles

**Single Source of Truth** · タスクカードの操作候補と実際のコマンドに同じ規則を適用します。

**Explicit Contracts** · 各引数の指定元は一つです。未知のフィールドや矛盾する入力は拒否します。

**Host-Controlled Access** · ホストが利用者とプロジェクトを特定します。過去の版にも現在の権限を適用します。

**Optimistic Concurrency** · 競合時は他の人の変更を保持します。最新の状態を読み直してから変更方法を決めます。

**Safe Retries** · 応答が失われた場合、同じ `clientMutationId` で同一のコマンドを再送できます。変更は一度だけ適用されます。

**Transactional Integrity** · データ、履歴、インデックスの更新はまとめて確定またはロールバックします。

**Versioned History** · タスクのリンクは現在の文書を開きます。報告書には文書の ID と版が残ります。

**Storage Independence** · データベースを切り替えてもデータモデルと操作仕様は共通です。復元先に接続し直してください。

**Embeddable Core** · Web 画面やクラウドサービス、特定の AI プロバイダーに依存せず利用できます。

**Interface Parity** · 人もエージェントも、権限の範囲内で、対応するどのインターフェースからでも同じ作業手順を完了できます。管理機能やホスト固有の機能は異なる場合があります。

**Agent Instructions** · リポジトリの指示はプロジェクトへの接続方法をエージェントに伝えます。プロジェクトの指示はそこでの作業方法を伝えます。

**Behavioral Testing** · 各テストは、製品の現行の要件を一つずつ検証します。要件に反するとテストは失敗し、要件に影響しない実装の変更では引き続き成功します。

## Integration

Cargo パッケージ `fourdt-core` は Rust で `fourdt_core` としてインポートします。実行ファイル名は `4dt` です。

| 目的 | Cargo オプション | 機能 |
| :--- | :--- | :--- |
| Core を組み込む | `--no-default-features` | Rust API、ストレージ、各種操作、整合性検査 |
| ローカルでエージェントを接続 | 既定 | CLI と stdio 経由の MCP ツール 18 個 |
| サービスに HTTP API を追加 | `--no-default-features --features web-api` | 共通の Axum ハンドラーとホスト用インターフェース |
| ローカルで Web を起動 | `--features web` | HTTP サーバーとビルド時に用意した互換 UI バンドル |

[Rust のサンプル (EN)](../RUST.md#run-a-complete-application) では、ローカルアプリと独自のアクセス制御を行うホストの両方を実行できます。

## Getting Started

[Linux、macOS、Windows でのビルド手順](../BUILDING.md) (EN)

Core 0.1.0 はソースからビルドします。安定版 Rust、Cargo、C コンパイラー、ネイティブビルドツールを用意してください。Linux または macOS で Core のルートから CLI をインストールし、専用の非公開ディレクトリを作成します。Cargo の bin ディレクトリが PATH に含まれていることを確認してください。コマンドが失敗したらそこで中止します。

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

CLI にサーバー、UI、クラウドアカウント、MCP は不要です。`4dt --version` で `4dt 0.1.0` と表示されることを確認してください。[デモ専用のデータベースを使う](../CLI.md#choose-the-destination-before-writing)ため、`FOURDT_SQLITE` と `FOURDT_POSTGRES` は設定せず、新しいディレクトリで次のコマンドを実行します。

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

プロジェクト `My Application`、文書 `overview`、計画中のタスク 1 が作成されます。データベースは `.4dt/project.sqlite` にあります。Windows ではビルド手順を参照してください。この例は Linux x86-64 で検証済みです。

## Working with AI Agents

リポジトリの `AGENTS.md` には次の接続方法のいずれかを記載してください。どちらも単独で使えます。

**[CLI (EN)](../CLI.md)**

```markdown
このプロジェクトでは CLI 経由で 4DreamTeam Core を使います。
新しいセッションの開始時に `4dt project resume --json` を実行してください。
対象のプロジェクトであることを確認し、コンテキストとエージェントへの指示を読んでください。
コマンドの引数は `4dt schema <command> --json` で確認してください。
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
このプロジェクトでは MCP 経由で 4DreamTeam Core を使います。
新しいセッションの開始時に `project_resume` を引数なしで呼び出してください。
対象のプロジェクトであることを確認し、コンテキストとエージェントへの指示を読んでください。
```

`projectId` を確認し、`brief`、`userInstructions`、`importantKnowledge` を読みます。必要なスキーマと文書の該当箇所だけを参照してください。所有者が Project でルールを設定します。コンテキストを取得してもタスクは開始されません。

新しいセッションでは、接続ファイルを変更せずに、同じプロジェクトから最新の指示を取得できます。 [2 つのセッションを試す (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> 所有者の認証情報を使える端末は所有者の権限を持ちます。Standalone MCP の `project_update` で変更できるのは `brief`、`userInstructions`、`importantKnowledge` のみで、理由の記載が必要です。アクセス制限を守り、信頼できるクライアントだけを接続してください。Core はデータベースファイルやバックアップを暗号化しません。

## Documentation

技術文書は英語です。

| 文書 | 内容 |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | ソースからのビルドとリクエストの流れ |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | プロジェクトのコンテキスト、文書、タスク |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | 検索、保存、復元 |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | 端末、stdio、エージェントのセッション |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP、組み込み、ローカル Web |
| [`ERRORS.md`](../ERRORS.md) | エラー、競合、再試行 |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | 開発への参加と非公開の脆弱性報告 |
| [`CHANGELOG.md`](../../CHANGELOG.md) | リリース履歴 |

## Contributing

修正、テスト、文書、新機能のプルリクエストを歓迎します。バグ修正には再現例を添えてください。すべての変更はマージ前にレビューします。

## License

4DreamTeam Core のソースコード、文書、例、テストには [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0) が適用されます。依存パッケージにはそれぞれのライセンスが適用されます。

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
