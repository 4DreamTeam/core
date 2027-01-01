<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Contexto, conhecimento e tarefas compartilhados entre pessoas e agentes de IA</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Início rápido</a> ·
  <a href="#components">Componentes</a> ·
  <a href="#architecture">Arquitetura</a> ·
  <a href="#storage">Armazenamento</a> ·
  <a href="#integration">Integração</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Documentação</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.es.md">Español</a> · <strong>Português (Brasil)</strong> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** é uma biblioteca Rust e uma aplicação local para equipes que trabalham com agentes de IA. Reúne decisões, documentos e tarefas com seus históricos. Você pode integrá-la à sua aplicação, usar a CLI ou conectar um agente pelo Model Context Protocol (MCP).

## Why 4DreamTeam Core?

Ao retomar uma tarefa, é importante saber o que foi decidido, quais requisitos valiam na aprovação e o que falta fazer. O Core guarda essas informações no projeto. Mesmo sem acesso às conversas anteriores, uma pessoa ou um agente pode consultar as decisões e as versões dos documentos.

## Components

| Componente | Função | Documentação (EN) | Código |
| :--- | :--- | :--- | :--- |
| **Project** | Nome, descrição, idioma, instruções para agentes, documentos importantes e configurações com um histórico comum. | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Documentos Markdown, seções, vínculos, permissões, versões, arquivamento, importação e exportação. | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | Tarefas, subtarefas, dependências, impedimentos, critérios de aceitação, relatórios e revisões. | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | Busca por frases, tolerância a erros de digitação e reconhecimento de flexões em inglês e russo. Exibe apenas documentos e tarefas com acesso permitido. | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | Arquivos do projeto, diagnósticos, cópias de segurança e recuperação. | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | Comandos locais para pessoas e agentes. | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 18 ferramentas via stdio (2026-07-28). | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | Manipuladores compartilhados do Axum. | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | Aplicações locais e integração em outras aplicações. | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | Servidor local de loopback com pacote de interface. | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

Uma equipe está implementando a exportação de faturas em CSV. A versão 3 da especificação define as colunas obrigatórias e sua ordem.

1. O **desenvolvedor** vincula a tarefa à especificação e define os critérios de aceitação.
2. O **agente** chama `project_resume`, abre a tarefa e lê a seção relevante.
3. O **responsável** envia os resultados dos testes e a especificação para revisão. O Core registra a versão do documento ao salvar o relatório.
4. O **revisor** aprova a entrega. Mais tarde, a equipe acrescenta uma coluna à especificação.

| Origem do vínculo | O que aparece para quem tem acesso |
| :--- | :--- |
| Tarefa | **v4** — requisitos atuais para a próxima alteração |
| Relatório aprovado | **v3** — requisitos registrados na entrega |

Conclua tarefas rotineiras diretamente. Exija revisão por tarefa ou defina esse requisito como padrão para novas tarefas.

[Executar o exemplo (EN)](../WORK.md#evidence)

## Architecture

A CLI, o MCP e o HTTP usam as mesmas operações das aplicações Rust. A aplicação hospedeira define o projeto e as permissões. O núcleo valida os comandos nesse contexto.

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
<summary><strong>Acompanhe um comando no código</strong></summary>

| Etapa | Local |
| :--- | :--- |
| Receber uma solicitação via CLI, MCP ou HTTP | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| Validar os parâmetros | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| Aplicar a política de acesso | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| Executar o comando e salvar o resultado | [`src/transaction.rs`](../../src/transaction.rs) |
| Atualizar o índice | [`src/search/index.rs`](../../src/search/index.rs) |
| Verificar o armazenamento ou restaurar o projeto | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

Se uma tarefa não puder ser concluída, consulte [`src/work/rules.rs`](../../src/work/rules.rs). A ficha da tarefa e o comando de conclusão usam as mesmas regras.

</details>

## Storage

Escolha onde armazenar o projeto.

- **SQLite** — Um arquivo local. O SQLite já vem integrado e dispensa servidor.
- **PostgreSQL** — Um banco dedicado em um servidor existente. O `4dt` local usa localhost ou um socket Unix.

As duas opções oferecem as mesmas operações, histórico, controle de concorrência, busca, diagnóstico e recuperação.

### SQLite ↔ PostgreSQL

O formato comum de backup permite mover o projeto **nos dois sentidos**. Comece com um arquivo local, migre para PostgreSQL e restaure em um novo arquivo SQLite preservando identificadores, números de tarefas, vínculos, registros arquivados e histórico.

Pause as gravações, crie uma cópia com `4dt storage backup`, valide com `4dt storage verify` e execute `4dt storage restore` em um destino vazio. Execute `4dt storage doctor` e confira os dados antes de redirecionar os clientes.

O teste em [`tests/recovery.py`](../../tests/recovery.py) compara todas as tabelas antes e depois do ciclo **SQLite → PostgreSQL → SQLite**.

> [!TIP]
> A exportação de Knowledge transfere o conteúdo atual e os vínculos. Documentos novos começam na versão 1. Para preservar o histórico do projeto, use o backup completo.

## Design Principles

**Single Source of Truth** · A ficha da tarefa e o comando aplicam a mesma regra.

**Explicit Contracts** · Cada argumento tem uma única origem. O Core rejeita campos desconhecidos e parâmetros conflitantes.

**Host-Controlled Access** · A aplicação hospedeira identifica o usuário e o projeto. As permissões atuais também valem para versões anteriores.

**Optimistic Concurrency** · Em caso de conflito, as alterações de outros usuários são preservadas. Consulte o estado atual antes de tentar novamente.

**Safe Retries** · Se a resposta se perder, repita o comando com os mesmos dados e `clientMutationId`. A alteração só é aplicada uma vez.

**Transactional Integrity** · Dados, histórico e índice são gravados ou revertidos juntos.

**Versioned History** · A tarefa aponta para o documento atual. O relatório preserva o identificador e a versão.

**Storage Independence** · O modelo de dados e os contratos permanecem iguais. Conecte a aplicação ao projeto restaurado.

**Embeddable Core** · A biblioteca funciona sem interface web, serviços de nuvem ou vínculo com um provedor específico de IA.

**Interface Parity** · Pessoas e agentes podem concluir o mesmo ciclo de trabalho por qualquer interface compatível, dentro de suas permissões. A administração e os recursos da aplicação hospedeira podem variar.

**Agent Instructions** · As instruções do repositório dizem aos agentes como se conectar ao projeto. As instruções do projeto dizem como trabalhar nele.

**Behavioral Testing** · Cada teste protege um requisito atual do produto. Ele detecta violações e continua passando quando a implementação muda sem afetar esse requisito.

## Integration

Importe o pacote Cargo `fourdt-core` como `fourdt_core` no Rust. O executável se chama `4dt`.

| Objetivo | Opções do Cargo | Recursos |
| :--- | :--- | :--- |
| Incorporar o Core | `--no-default-features` | API Rust, armazenamento, operações e verificação de integridade |
| Conectar um agente local | Padrão | CLI e 18 ferramentas MCP via stdio |
| Adicionar HTTP ao serviço | `--no-default-features --features web-api` | Manipuladores compartilhados do Axum e interface da aplicação hospedeira |
| Executar a aplicação web local | `--features web` | Servidor HTTP e pacote de interface compatível fornecido na compilação |

[Execute os exemplos em Rust (EN)](../RUST.md#run-a-complete-application) para testar uma aplicação local ou uma aplicação hospedeira com suas próprias regras de acesso.

## Getting Started

[Compilação no Linux, macOS e Windows](../BUILDING.md) (EN)

O Core 0.1.0 é compilado a partir do código-fonte. Instale o Rust estável, o Cargo, um compilador de C e as ferramentas de compilação nativas. Na raiz do Core, no Linux ou macOS, instale a CLI e crie um diretório privado. Verifique se o diretório bin do Cargo está no PATH. Pare se algum comando falhar.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

A CLI funciona sem servidor, interface gráfica, conta na nuvem ou MCP. Verifique se `4dt --version` exibe `4dt 0.1.0`. Execute os comandos no novo diretório sem definir `FOURDT_SQLITE` nem `FOURDT_POSTGRES` para que o exemplo [use seu próprio banco de dados](../CLI.md#choose-the-destination-before-writing).

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Você terá o projeto `My Application`, o documento `overview` e a tarefa 1 planejada. O banco fica em `.4dt/project.sqlite`. Para Windows, consulte as instruções de compilação. O exemplo foi testado no Linux x86-64.

## Working with AI Agents

Escolha uma forma de conexão para o `AGENTS.md` do seu repositório. Cada opção funciona sozinha.

**[CLI (EN)](../CLI.md)**

```markdown
Este projeto usa o 4DreamTeam Core pela CLI.
No início de uma nova sessão, execute `4dt project resume --json`.
Confira a identidade do projeto e leia o contexto e as instruções para agentes.
Use `4dt schema <command> --json` para consultar os argumentos de um comando.
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
Este projeto usa o 4DreamTeam Core por MCP.
No início de uma nova sessão, chame `project_resume` sem argumentos.
Confira a identidade do projeto e leia o contexto e as instruções para agentes.
```

Confira `projectId` e leia `brief`, `userInstructions` e `importantKnowledge`. Consulte apenas os esquemas e as seções relevantes. O proprietário define as regras em Project. Recuperar o contexto não inicia uma tarefa.

Em uma nova sessão, o agente lê as instruções atualizadas do mesmo projeto sem alterar o arquivo de conexão. [Testar as duas sessões (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> Um terminal com as credenciais do proprietário tem as permissões dele. No Standalone MCP, `project_update` aceita apenas `brief`, `userInstructions` e `importantKnowledge` e exige justificativa. Respeite as restrições de acesso. Conecte apenas clientes confiáveis. O Core não criptografa os arquivos do banco nem as cópias de segurança.

## Documentation

A documentação técnica está em inglês.

| Documento | Conteúdo |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | Compilação e fluxo das solicitações |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | Contexto do projeto, documentos e tarefas |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | Busca, armazenamento e recuperação |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | Terminal, stdio e sessões de agentes |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP, integração e Web local |
| [`ERRORS.md`](../ERRORS.md) | Erros, conflitos e novas tentativas |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | Contribuições e comunicação privada de falhas de segurança |
| [`CHANGELOG.md`](../../CHANGELOG.md) | Histórico de versões |

## Contributing

Aceitamos pull requests com correções, testes, documentação e recursos novos. Inclua um exemplo que reproduza o erro corrigido. Toda alteração passa por revisão antes da integração.

## License

Código, documentação, exemplos e testes do 4DreamTeam Core seguem a licença [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). As dependências mantêm suas próprias licenças.

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
