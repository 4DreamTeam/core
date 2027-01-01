<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Contexto, conocimientos y tareas compartidos entre personas y agentes de IA</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Inicio rápido</a> ·
  <a href="#components">Componentes</a> ·
  <a href="#architecture">Arquitectura</a> ·
  <a href="#storage">Almacenamiento</a> ·
  <a href="#integration">Integración</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Documentación</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <strong>Español</strong> · <a href="README.pt-BR.md">Português (Brasil)</a> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** es una biblioteca de Rust y una aplicación local para equipos que trabajan con agentes de IA. Reúne decisiones, documentos y tareas con su historial. Puedes integrarla en tu aplicación, usar la CLI o conectar un agente mediante Model Context Protocol (MCP).

## Why 4DreamTeam Core?

Quien retoma una tarea necesita saber qué se decidió, qué requisitos se aplicaron al aceptar el trabajo y qué queda pendiente. Core conserva esa información en el proyecto. Una persona o un agente puede consultar las decisiones y las revisiones pertinentes sin acceder a los chats anteriores.

## Components

| Componente | Función | Documentación (EN) | Código |
| :--- | :--- | :--- | :--- |
| **Project** | Nombre, descripción, idioma, instrucciones para agentes, documentos importantes y ajustes con un historial común. | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Documentos Markdown, secciones, enlaces, permisos, revisiones, archivo, importación y exportación. | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | Tareas, subtareas, dependencias, bloqueos, criterios de aceptación, informes y revisiones. | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | Busca frases, tolera erratas y reconoce variantes de palabras en inglés y ruso. Solo muestra documentos y tareas accesibles. | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | Archivos del proyecto, diagnósticos, copias de seguridad y recuperación. | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | Comandos locales para personas y agentes. | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 18 herramientas por stdio (2026-07-28). | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | Controladores compartidos de Axum. | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | Aplicaciones locales e integración en otras aplicaciones. | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | Servidor local de bucle invertido con un paquete de interfaz. | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

Un equipo añade la exportación de facturas a CSV. La revisión 3 de la especificación define las columnas obligatorias y su orden.

1. El **desarrollador** vincula la tarea a la especificación y define los criterios de aceptación.
2. El **agente** llama a `project_resume`, abre la tarea y lee la sección pertinente.
3. El **responsable** envía los resultados de las pruebas y la especificación a revisión. Core registra la versión al guardar el informe.
4. El **revisor** acepta el trabajo. Más adelante, el equipo añade una columna a la especificación.

| Origen del enlace | Qué ve quien tiene permiso de lectura |
| :--- | :--- |
| Tarea | **v4** — requisitos actuales para el próximo cambio |
| Informe aceptado | **v3** — requisitos registrados en el informe |

Puedes cerrar directamente las tareas cotidianas. Exige revisión para una tarea concreta o por defecto para las nuevas tareas del proyecto.

[Ejecutar el ejemplo (EN)](../WORK.md#evidence)

## Architecture

La CLI, MCP y HTTP usan las mismas operaciones que las aplicaciones en Rust. La aplicación anfitriona establece el proyecto y los permisos. El motor valida los comandos en ese contexto.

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
<summary><strong>Seguir un comando en el código</strong></summary>

| Paso | Ubicación |
| :--- | :--- |
| Recibir una solicitud CLI, MCP o HTTP | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| Validar los parámetros | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| Aplicar la política de acceso | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| Ejecutar el comando y guardar el resultado | [`src/transaction.rs`](../../src/transaction.rs) |
| Actualizar el índice | [`src/search/index.rs`](../../src/search/index.rs) |
| Comprobar o restaurar el proyecto | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

Si una tarea no se puede cerrar, consulta [`src/work/rules.rs`](../../src/work/rules.rs). La ficha y el comando de cierre usan las mismas reglas.

</details>

## Storage

Elige dónde guardar el proyecto.

- **SQLite** — Un archivo local. SQLite viene integrado y no requiere servidor.
- **PostgreSQL** — Una base de datos dedicada en un servidor existente. `4dt` se conecta por localhost o un socket Unix.

Ambas opciones ofrecen las mismas operaciones, historial, control de versiones, búsqueda, diagnóstico y recuperación.

### SQLite ↔ PostgreSQL

Un formato común de copia de seguridad permite mover proyectos **en ambos sentidos**. Puedes pasar de un archivo local a PostgreSQL y volver a un archivo SQLite nuevo conservando identificadores, números de tarea, vínculos, archivos e historial.

Pausa las escrituras, crea una copia con `4dt storage backup`, compruébala con `4dt storage verify` y ejecuta `4dt storage restore` en un destino vacío. Ejecuta `4dt storage doctor` y compara los datos antes de cambiar las conexiones.

La prueba de [`tests/recovery.py`](../../tests/recovery.py) compara todas las tablas antes y después del recorrido **SQLite → PostgreSQL → SQLite**.

> [!TIP]
> La exportación de Knowledge transfiere el contenido actual y sus enlaces. Los documentos nuevos empiezan en la versión 1. Usa una copia completa para conservar el historial.

## Design Principles

**Single Source of Truth** · La ficha de la tarea y el comando aplican la misma regla.

**Explicit Contracts** · Cada argumento tiene un único origen. Core rechaza campos desconocidos y parámetros contradictorios.

**Host-Controlled Access** · El anfitrión identifica al usuario y selecciona el proyecto. Los permisos actuales también rigen el acceso al historial.

**Optimistic Concurrency** · Un conflicto de versiones preserva los cambios ajenos. Vuelve a leer el estado antes de decidir cómo proceder.

**Safe Retries** · Si se pierde la respuesta, repite el mismo comando con el mismo `clientMutationId`. El cambio se aplica una sola vez.

**Transactional Integrity** · Los datos, el historial y el índice se actualizan o revierten juntos.

**Versioned History** · La tarea apunta al documento actual. El informe conserva su identificador y revisión.

**Storage Independence** · El modelo de datos y los contratos se mantienen al cambiar de base. Conecta la aplicación al proyecto restaurado.

**Embeddable Core** · La biblioteca funciona sin interfaz web, servicios en la nube ni dependencia de un proveedor de IA concreto.

**Interface Parity** · Las personas y los agentes pueden completar el mismo ciclo de trabajo en cualquier interfaz admitida dentro de sus permisos. La administración y las funciones del anfitrión pueden variar.

**Agent Instructions** · Las instrucciones del repositorio indican a los agentes cómo conectarse al proyecto. Las del proyecto les indican cómo trabajar en él.

**Behavioral Testing** · Cada prueba protege un requisito vigente del producto. Detecta los incumplimientos y sigue pasando si cambia la implementación sin que se vea afectado ese requisito.

## Integration

El paquete Cargo `fourdt-core` se importa como `fourdt_core` en Rust. El ejecutable se llama `4dt`.

| Objetivo | Opciones de Cargo | Incluye |
| :--- | :--- | :--- |
| Integrar Core | `--no-default-features` | API de Rust, almacenamiento, operaciones y comprobaciones de integridad |
| Conectar un agente local | Por defecto | CLI y 18 herramientas MCP por stdio |
| Añadir HTTP a un servicio | `--no-default-features --features web-api` | Controladores compartidos de Axum e interfaz del anfitrión |
| Ejecutar la web local | `--features web` | Servidor HTTP y paquete de interfaz compatible aportado al compilar |

[Ejecuta los ejemplos en Rust (EN)](../RUST.md#run-a-complete-application) para probar una aplicación local o una aplicación anfitriona con su propia política de acceso.

## Getting Started

[Compilar en Linux, macOS o Windows](../BUILDING.md) (EN)

Core 0.1.0 se compila desde el código fuente. Instala Rust estable, Cargo, un compilador de C y las herramientas de compilación nativas. Desde la raíz de Core en Linux o macOS, instala la CLI y crea un directorio privado nuevo. Comprueba que el directorio bin de Cargo esté en PATH. Si falla algún comando, detente.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

La CLI funciona sin servidor, interfaz gráfica, cuenta en la nube ni MCP. Comprueba que `4dt --version` muestre `4dt 0.1.0`. Ejecuta los comandos en el nuevo directorio sin definir `FOURDT_SQLITE` ni `FOURDT_POSTGRES` para que el ejemplo [use su propia base de datos](../CLI.md#choose-the-destination-before-writing).

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Se crean el proyecto `My Application`, el documento `overview` y la tarea 1 en estado planificado. La base de datos está en `.4dt/project.sqlite`. Para Windows, consulta las instrucciones de compilación. El ejemplo se probó en Linux x86-64.

## Working with AI Agents

Elige una opción de conexión para el archivo `AGENTS.md` de tu repositorio. Cada una funciona por separado.

**[CLI (EN)](../CLI.md)**

```markdown
Este proyecto utiliza 4DreamTeam Core mediante la CLI.
Al comenzar una sesión nueva, ejecuta `4dt project resume --json`.
Comprueba la identidad del proyecto y lee su contexto y las instrucciones para agentes.
Usa `4dt schema <command> --json` para consultar los argumentos de un comando.
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
Este proyecto utiliza 4DreamTeam Core mediante MCP.
Al comenzar una sesión nueva, llama a `project_resume` sin argumentos.
Comprueba la identidad del proyecto y lee su contexto y las instrucciones para agentes.
```

Comprueba `projectId` y lee `brief`, `userInstructions` e `importantKnowledge`. Consulta solo los esquemas y las secciones pertinentes. El propietario establece las reglas en Project. Recuperar el contexto no inicia ninguna tarea.

En una sesión nueva, el agente lee las instrucciones actualizadas del mismo proyecto sin modificar el archivo de conexión. [Probar las dos sesiones (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> Un terminal con credenciales del propietario tiene sus permisos. En Standalone MCP, `project_update` solo admite `brief`, `userInstructions` e `importantKnowledge` y exige un motivo. Respeta las restricciones de acceso. Conecta solo clientes de confianza. Core no cifra los archivos de la base de datos ni las copias de seguridad.

## Documentation

La documentación técnica está en inglés.

| Documento | Contenido |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | Compilación y recorrido de las solicitudes |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | Contexto del proyecto, documentos y tareas |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | Búsqueda, almacenamiento y recuperación |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | Terminal, stdio y sesiones de agentes |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP, integración y web local |
| [`ERRORS.md`](../ERRORS.md) | Errores, conflictos y reintentos |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | Contribuciones e informes de seguridad privados |
| [`CHANGELOG.md`](../../CHANGELOG.md) | Historial de versiones |

## Contributing

Aceptamos pull requests con correcciones, pruebas, documentación y funciones nuevas. Incluye un ejemplo que reproduzca el fallo. Todos los cambios se revisan antes de integrarse.

## License

El código, la documentación, los ejemplos y las pruebas de 4DreamTeam Core se distribuyen bajo la licencia [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Las dependencias conservan sus propias licencias.

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
