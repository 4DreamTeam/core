<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Общий контекст, знания и задачи для людей и ИИ-агентов</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Быстрый старт</a> ·
  <a href="#components">Компоненты</a> ·
  <a href="#architecture">Архитектура</a> ·
  <a href="#storage">Хранение данных</a> ·
  <a href="#integration">Интеграция</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Документация</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.es.md">Español</a> · <a href="README.pt-BR.md">Português (Brasil)</a> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <a href="README.fr.md">Français</a> · <strong>Русский</strong>
</p>

---

**4DreamTeam Core** — библиотека на Rust и локальное приложение для совместной работы над проектом. Core хранит решения, связывает документы с задачами и сохраняет историю изменений. Его можно встроить в своё приложение, использовать из командной строки или подключить к ИИ-агенту через Model Context Protocol (MCP).

## Why 4DreamTeam Core?

Когда работу продолжает другой человек или новый агент, ему важно знать, что уже решено, по каким требованиям приняли предыдущую работу и что осталось сделать. Core хранит эти сведения в проекте. Даже без доступа к переписке новый участник может открыть текущую задачу, проследить историю решений и найти нужную редакцию документа.

## Components

| Компонент | За что отвечает | Документация (EN) | Точка входа в код |
| :--- | :--- | :--- | :--- |
| **Project** | Название, описание, язык, инструкции агентам, важные знания и настройки. Одна версия и общая история проекта. | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Документы в Markdown, разделы, связи, права доступа, редакции и архив. Импорт и экспорт знаний. | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | Задачи и подзадачи, зависимости, препятствия, критерии приёмки, отчёты и ревью. | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | Ищет по фразам, учитывает опечатки и формы слов на русском и английском. В выдачу попадают только доступные участнику документы и задачи. | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | Файлы проекта, диагностика, резервное копирование и восстановление. | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | Локальные команды для людей и агентов. | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 18 инструментов через stdio (2026-07-28). | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | Общие обработчики Axum. | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | Локальные приложения и встраивание. | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | Локальный сервер с комплектом UI. | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

Представьте, что команда добавляет экспорт счетов в CSV. В третьей редакции спецификации указаны обязательные столбцы и порядок их следования.

1. **Разработчик** связывает задачу со спецификацией и задаёт критерии приёмки.
2. **Агент** получает контекст проекта через `project_resume`, открывает задачу и читает нужный раздел спецификации.
3. **Исполнитель** сдаёт работу на ревью. В отчёт он добавляет результаты тестов и ссылку на спецификацию. Core фиксирует её редакцию на момент сохранения отчёта.
4. **Ревьюер** проверяет результат и принимает работу. Позже команда добавляет в спецификацию ещё один столбец.

| Где открыть спецификацию | Что увидит участник с правом чтения |
| :--- | :--- |
| В задаче | **v4** — актуальные требования к следующей доработке |
| В принятом отчёте | **v3** — требования, зафиксированные при сдаче работы |

Для повседневных задач можно выбрать прямое завершение. Если результат требует проверки, включите обязательное ревью для отдельной задачи или задайте его по умолчанию для новых задач проекта.

[Выполнить пример (EN)](../WORK.md#evidence)

## Architecture

CLI, MCP и HTTP используют те же операции ядра, которые доступны приложению на Rust. Хост определяет проект и полномочия вызывающей стороны. Ядро проверяет команды и выполняет операции в этом контексте.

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
<summary><strong>Как проследить путь команды в исходниках</strong></summary>

| Шаг | Где смотреть |
| :--- | :--- |
| Принять запрос CLI, MCP или HTTP | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| Разобрать параметры и проверить формат | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| Определить контекст и применить политику доступа | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| Выполнить изменение и сохранить результат | [`src/transaction.rs`](../../src/transaction.rs) и модуль соответствующей операции |
| Обновить поисковый индекс | [`src/search/index.rs`](../../src/search/index.rs) |
| Проверить хранилище или восстановить проект | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

Например, чтобы понять, почему задачу нельзя завершить, начните с [`src/work/rules.rs`](../../src/work/rules.rs). Здесь определены правила, которые используют и карточка задачи, и команда завершения.

</details>

## Storage

Выберите, где хранить проект.

- **SQLite** — один локальный файл. SQLite встроена в Core, отдельный сервер не требуется.
- **PostgreSQL** — отдельная база на сервере. Можно использовать существующую инфраструктуру и привычные инструменты администрирования. Локальный `4dt` подключается через localhost или Unix-сокет.

В обоих вариантах доступны одни и те же операции с проектом, знаниями и задачами. История изменений, контроль версий, поиск, диагностика и восстановление работают через общий API.

### SQLite ↔ PostgreSQL

Единый формат резервной копии позволяет переносить проект **в обоих направлениях**. Например, начните работу с локального файла, перенесите проект в PostgreSQL, а позднее восстановите его в новый файл SQLite. Сохранятся идентификаторы, номера задач, документы, связи, архив и история изменений.

Перед переносом приостановите запись. Создайте снимок командой `4dt storage backup`, проверьте его через `4dt storage verify` и выполните `4dt storage restore` в пустое хранилище. Перед переключением клиентов проверьте восстановленный проект командой `4dt storage doctor` и сверьте данные.

В [`tests/recovery.py`](../../tests/recovery.py) проект проходит полный цикл **SQLite → PostgreSQL → SQLite**. Тест сравнивает содержимое всех таблиц до и после переноса.

> [!TIP]
> Для передачи отдельных документов в другой проект используйте экспорт Knowledge. Он переносит актуальное содержимое и связи. Новые документы начинают историю с первой версии. Чтобы сохранить всю историю проекта, используйте полную резервную копию.

## Design Principles

**Single Source of Truth** · Правило задаётся в одном месте. Карточка задачи и команда её выполнения одинаково определяют, допустимо ли действие.

**Explicit Contracts** · У каждого аргумента один источник. Core отклоняет неизвестные поля и противоречивые параметры.

**Host-Controlled Access** · Хост устанавливает личность участника и выбирает проект. Текущие полномочия определяют доступ в том числе к историческим редакциям.

**Optimistic Concurrency** · При конфликте версий клиент перечитывает состояние и решает, как применить правку. Чужое изменение сохраняется.

**Safe Retries** · Если ответ потерян, клиент может повторить ту же команду с тем же `clientMutationId`. Core распознает повтор и не применит изменение дважды.

**Transactional Integrity** · Изменение данных, запись истории и обновление индекса фиксируются в одной транзакции. При ошибке они откатываются вместе.

**Versioned History** · Ссылка в задаче ведёт к актуальному документу. Материал отчёта сохраняет идентификатор и версию документа для последующей проверки.

**Storage Independence** · Переход между SQLite и PostgreSQL сохраняет модель данных и контракты операций. Приложению достаточно изменить подключение к восстановленному проекту.

**Embeddable Core** · Библиотеку можно использовать без Web-интерфейса, облачного сервиса и привязки к поставщику ИИ-моделей.

**Interface Parity** · Человек и агент могут пройти один и тот же рабочий цикл через любой поддерживаемый интерфейс в пределах своих полномочий. Администрирование и функции хостов могут различаться.

**Agent Instructions** · Инструкции в репозитории определяют, как агент подключается к проекту. Инструкции в проекте определяют, как агент с ним работает.

**Behavioral Testing** · Каждый тест защищает актуальное свойство продукта. Он выявляет нарушение этого свойства и продолжает проходить при изменениях реализации, которые его сохраняют.

## Integration

Один пакет Cargo `fourdt-core` собирается в нескольких конфигурациях. В Rust библиотека импортируется как `fourdt_core`. Локальная программа называется `4dt`.

| Задача | Конфигурация Cargo | Что входит |
| :--- | :--- | :--- |
| Встроить Core в приложение | `--no-default-features` | Rust API, хранилище, операции с данными и проверка целостности |
| Подключить агента локально | По умолчанию | CLI и 18 инструментов MCP через stdio |
| Добавить HTTP API в свой сервис | `--no-default-features --features web-api` | Общие обработчики Axum и интерфейс хоста |
| Запустить локальный Web | `--features web` | HTTP-сервер и совместимый комплект UI, предоставленный при сборке |

[Запустите примеры на Rust (EN)](../RUST.md#run-a-complete-application), чтобы попробовать локальное приложение или хост с собственными правилами доступа.

## Getting Started

[Инструкции по сборке для Linux, macOS и Windows](../BUILDING.md) (EN)

Core 0.1.0 собирается из исходников. Установите стабильную версию Rust, Cargo, компилятор C и системные инструменты сборки. В Linux или macOS из корня Core установите CLI и создайте новый приватный каталог. Убедитесь, что каталог bin из Cargo входит в PATH. При ошибке остановитесь.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

Для CLI не нужны сервер, UI, облачный аккаунт или MCP. Убедитесь, что `4dt --version` выводит `4dt 0.1.0`. Выполните команды в новом каталоге. Чтобы у примера была [своя база](../CLI.md#choose-the-destination-before-writing), оставьте `FOURDT_SQLITE` и `FOURDT_POSTGRES` незаданными.

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

В результате появятся проект `My Application`, документ `overview` и задача №1 в плане. База находится в `.4dt/project.sqlite`. Для Windows см. инструкцию по сборке. Пример проверен на Linux x86-64.

## Working with AI Agents

Для `AGENTS.md` в своём репозитории выберите один из двух способов подключения. Каждого из них достаточно.

**[CLI (EN)](../CLI.md)**

```markdown
Этот проект использует 4DreamTeam Core через CLI.
В начале новой сессии выполни `4dt project resume --json`.
Проверь, что выбран нужный проект, прочитай его контекст и инструкции для агентов.
Чтобы узнать аргументы команды, используй `4dt schema <command> --json`.
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
Этот проект использует 4DreamTeam Core через MCP.
В начале новой сессии вызови `project_resume` без аргументов.
Проверь, что выбран нужный проект, прочитай его контекст и инструкции для агентов.
```

Сверьте `projectId` и прочитайте `brief`, `userInstructions` и `importantKnowledge`. Открывайте только нужные схемы и разделы документов. Владелец задаёт правила в Project. Получение контекста само по себе не начинает задачу.

В новой сессии агент читает обновлённые инструкции из того же проекта. Файл подключения остаётся прежним. [Проверить пример с двумя сессиями (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> Терминал с доступом владельца даёт его полномочия. В Standalone MCP команда `project_update` принимает только `brief`, `userInstructions` и `importantKnowledge` и требует обоснования. Соблюдайте ограничения доступа. Подключайте только доверенные клиенты. Core не шифрует файлы БД и резервные копии.

## Documentation

Техническая документация ведётся на английском языке.

| Документ | Содержание |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | Сборка из исходников и путь запроса |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | Контекст проекта, документы и задачи |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | Поиск, хранение и восстановление |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | Терминал, stdio и сессии агентов |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP, встраивание и локальный Web |
| [`ERRORS.md`](../ERRORS.md) | Ошибки, конфликты и повторы |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | Участие в разработке и конфиденциальные сообщения об уязвимостях |
| [`CHANGELOG.md`](../../CHANGELOG.md) | История выпусков |

## Contributing

Мы принимаем pull requests с исправлениями, тестами, улучшениями документации и новыми возможностями. Для исправления ошибки добавьте пример, который её воспроизводит. Все изменения проходят ревью перед включением в проект.

## License

Исходный код, документация, примеры и тесты 4DreamTeam Core распространяются по [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Зависимости сохраняют собственные лицензии.

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
