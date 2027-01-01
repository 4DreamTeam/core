<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Gemeinsamer Projektkontext, Wissen und Aufgaben für Menschen und KI-Agenten</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Schnellstart</a> ·
  <a href="#components">Komponenten</a> ·
  <a href="#architecture">Architektur</a> ·
  <a href="#storage">Datenspeicherung</a> ·
  <a href="#integration">Integration</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Dokumentation</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.es.md">Español</a> · <a href="README.pt-BR.md">Português (Brasil)</a> · <a href="README.ja.md">日本語</a> · <strong>Deutsch</strong> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** ist eine Rust-Bibliothek und eine lokale Anwendung für die Zusammenarbeit mit KI-Agenten. Core verwaltet Entscheidungen, Dokumente und Aufgaben samt Änderungshistorie. Du kannst Core einbetten, per CLI bedienen oder über das Model Context Protocol (MCP) mit einem Agenten verbinden.

## Why 4DreamTeam Core?

Wer eine Aufgabe übernimmt, möchte wissen, was das Team entschieden hat, welche Anforderungen bei der Abnahme galten und was noch offen ist. Core bewahrt diese Informationen im Projekt auf. So können neue Teammitglieder und Agenten Entscheidungen und Dokumentversionen auch ohne frühere Chatverläufe nachvollziehen.

## Components

| Komponente | Aufgabe | Dokumentation (EN) | Quellcode |
| :--- | :--- | :--- | :--- |
| **Project** | Name, Beschreibung, Sprache, Anweisungen für Agenten, wichtige Dokumente und Einstellungen mit gemeinsamer Versionshistorie. | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Markdown-Dokumente, Abschnitte, Verknüpfungen, Rechte, Versionen, Archivierung, Import und Export. | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | Aufgaben, Teilaufgaben, Abhängigkeiten, Hindernisse, Abnahmekriterien, Berichte und Reviews. | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | Phrasensuche, Tippfehlertoleranz und Wortstammerkennung für Englisch und Russisch. Ergebnisse enthalten nur lesbare Dokumente und Aufgaben. | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | Projektdateien, Diagnose, Sicherung und Wiederherstellung. | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | Lokale Befehle für Menschen und Agenten. | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 18 Werkzeuge über stdio (2026-07-28). | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | Gemeinsame Axum-Handler. | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | Lokale Anwendungen und Einbettung. | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | Loopback-Server mit UI-Paket. | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

Ein Team entwickelt einen CSV-Export für Rechnungen. Version 3 der Spezifikation legt die Pflichtspalten und ihre Reihenfolge fest.

1. Ein **Entwickler** verknüpft die Aufgabe mit der Spezifikation und legt Abnahmekriterien fest.
2. Ein **Agent** ruft `project_resume` auf, öffnet die Aufgabe und liest den passenden Abschnitt.
3. Die **verantwortliche Person** reicht Testergebnisse und Spezifikation zum Review ein. Core erfasst die Dokumentversion beim Speichern des Berichts.
4. Die **prüfende Person** nimmt die Arbeit ab. Später ergänzt das Team die Spezifikation um eine Spalte.

| Link in der jeweiligen Ansicht | Sichtbare Fassung bei Leseberechtigung |
| :--- | :--- |
| Aufgabe | **v4** — aktuelle Anforderungen für die nächste Änderung |
| Abgenommener Bericht | **v3** — im Bericht festgehaltene Anforderungen |

Routineaufgaben kannst du direkt abschließen. Ein verpflichtendes Review lässt sich pro Aufgabe oder als Vorgabe für neue Aufgaben festlegen.

[Beispiel ausführen (EN)](../WORK.md#evidence)

## Architecture

CLI, MCP und HTTP verwenden dieselben Kernoperationen wie Rust-Anwendungen. Der Host legt Projekt und Berechtigungen fest. Die Engine prüft Befehle in diesem Kontext.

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
<summary><strong>Einen Befehl im Quellcode verfolgen</strong></summary>

| Schritt | Einstieg |
| :--- | :--- |
| CLI-, MCP- oder HTTP-Anfrage empfangen | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| Eingaben prüfen | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| Zugriffsregeln anwenden | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| Befehl ausführen und Ergebnis speichern | [`src/transaction.rs`](../../src/transaction.rs) |
| Suchindex aktualisieren | [`src/search/index.rs`](../../src/search/index.rs) |
| Speicher prüfen oder Projekt wiederherstellen | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

Wenn sich eine Aufgabe nicht abschließen lässt, beginne bei [`src/work/rules.rs`](../../src/work/rules.rs). Aufgabenkarte und Abschlussbefehl verwenden dieselben Regeln.

</details>

## Storage

Wähle den Speicherort für dein Projekt.

- **SQLite** — Eine lokale Datei. SQLite ist eingebettet und benötigt keinen separaten Server.
- **PostgreSQL** — Eine eigene Datenbank auf einem vorhandenen Server. Das lokale Programm `4dt` nutzt localhost oder einen Unix-Socket.

Beide Varianten bieten dieselben Projekt-, Dokument- und Aufgabenfunktionen einschließlich Historie, Konfliktprüfung, Suche, Diagnose und Wiederherstellung.

### SQLite ↔ PostgreSQL

Das gemeinsame Sicherungsformat ermöglicht den Wechsel **in beide Richtungen**. Du kannst eine lokale Datei nach PostgreSQL übertragen und später in einer neuen SQLite-Datei wiederherstellen. IDs, Aufgabennummern, Verknüpfungen, archivierte Einträge und Historie bleiben erhalten.

Pausiere Schreibzugriffe, erstelle mit `4dt storage backup` eine Sicherung, prüfe sie mit `4dt storage verify` und stelle sie mit `4dt storage restore` in einem leeren Ziel wieder her. Führe `4dt storage doctor` aus und vergleiche die Daten vor dem Umschalten.

Der Test in [`tests/recovery.py`](../../tests/recovery.py) vergleicht alle Tabellen vor und nach dem Durchlauf **SQLite → PostgreSQL → SQLite**.

> [!TIP]
> Der Knowledge-Export überträgt aktuelle Inhalte und Verknüpfungen. Neue Dokumente beginnen bei Version 1. Für die gesamte Projekthistorie brauchst du eine vollständige Sicherung.

## Design Principles

**Single Source of Truth** · Aufgabenkarte und Befehl entscheiden anhand derselben Regel über zulässige Aktionen.

**Explicit Contracts** · Jedes Argument hat eine Quelle. Unbekannte Felder und widersprüchliche Angaben werden abgewiesen.

**Host-Controlled Access** · Der Host bestimmt Identität und Projekt. Aktuelle Berechtigungen gelten auch für frühere Versionen.

**Optimistic Concurrency** · Bei Versionskonflikten bleiben fremde Änderungen erhalten. Lies den aktuellen Stand vor einem neuen Versuch.

**Safe Retries** · Geht die Antwort verloren, wiederhole den identischen Befehl mit derselben `clientMutationId`. Die Änderung wird nur einmal angewendet.

**Transactional Integrity** · Daten, Historie und Index werden gemeinsam gespeichert oder zurückgesetzt.

**Versioned History** · Aufgaben verweisen auf aktuelle Dokumente. Berichte halten Dokument-ID und Version fest.

**Storage Independence** · Datenmodell und Schnittstellen bleiben beim Wechsel erhalten. Verbinde die Anwendung mit dem wiederhergestellten Projekt.

**Embeddable Core** · Die Bibliothek funktioniert ohne Weboberfläche, Cloud-Dienst oder Bindung an einen bestimmten KI-Anbieter.

**Interface Parity** · Menschen und Agenten können im Rahmen ihrer Berechtigungen über jede unterstützte Schnittstelle denselben Arbeitsablauf durchlaufen. Verwaltung und Hostfunktionen können sich unterscheiden.

**Agent Instructions** · Die Anweisungen im Repository erklären Agenten, wie sie sich mit dem Projekt verbinden. Die Anweisungen im Projekt legen fest, wie sie darin arbeiten.

**Behavioral Testing** · Jeder Test sichert eine aktuelle Produktanforderung ab. Er erkennt Verstöße und bleibt erfolgreich, wenn sich die Implementierung ändert, ohne diese Anforderung zu berühren.

## Integration

Das Cargo-Paket `fourdt-core` wird in Rust als `fourdt_core` importiert. Die ausführbare Datei heißt `4dt`.

| Ziel | Cargo-Optionen | Umfang |
| :--- | :--- | :--- |
| Core einbetten | `--no-default-features` | Rust-API, Speicherung, Fachlogik und Integritätsprüfungen |
| Lokalen Agenten verbinden | Standard | CLI und 18 MCP-Werkzeuge über stdio |
| HTTP-API integrieren | `--no-default-features --features web-api` | Gemeinsame Axum-Handler und Host-Schnittstelle |
| Lokale Webanwendung starten | `--features web` | HTTP-Server und beim Build bereitgestelltes kompatibles UI-Paket |

[Führe die Rust-Beispiele aus (EN)](../RUST.md#run-a-complete-application), um eine lokale Anwendung oder einen Host mit eigenen Zugriffsregeln auszuprobieren.

## Getting Started

[Build unter Linux, macOS und Windows](../BUILDING.md) (EN)

Core 0.1.0 wird aus dem Quellcode gebaut. Installiere die stabile Rust-Version, Cargo, einen C-Compiler und die nativen Build-Werkzeuge. Installiere unter Linux oder macOS die CLI aus dem Core-Stammverzeichnis und erstelle ein neues privates Verzeichnis. Prüfe, ob das bin-Verzeichnis von Cargo im PATH steht. Brich bei Fehlern ab.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

Die CLI läuft ohne Server, UI, Cloud-Konto oder MCP. Prüfe, ob `4dt --version` die Ausgabe `4dt 0.1.0` liefert. Führe die Befehle im neuen Verzeichnis aus. Lass `FOURDT_SQLITE` und `FOURDT_POSTGRES` ungesetzt, damit das Beispiel [eine eigene Datenbank verwendet](../CLI.md#choose-the-destination-before-writing).

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Du erhältst das Projekt `My Application`, das Dokument `overview` und die geplante Aufgabe 1. Die Datenbank liegt in `.4dt/project.sqlite`. Für Windows siehe die Bauanleitung. Das Beispiel wurde unter Linux x86-64 getestet.

## Working with AI Agents

Wähle für die Datei `AGENTS.md` in deinem Repository eine der beiden Verbindungen. Jede funktioniert für sich.

**[CLI (EN)](../CLI.md)**

```markdown
Dieses Projekt nutzt 4DreamTeam Core über die CLI.
Führe zu Beginn einer neuen Sitzung `4dt project resume --json` aus.
Prüfe die Projektidentität und lies den Kontext und die Anweisungen für Agenten.
Mit `4dt schema <command> --json` kannst du die Argumente eines Befehls nachschlagen.
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
Dieses Projekt nutzt 4DreamTeam Core über MCP.
Rufe zu Beginn einer neuen Sitzung `project_resume` ohne Argumente auf.
Prüfe die Projektidentität und lies den Kontext und die Anweisungen für Agenten.
```

Prüfe `projectId` und lies `brief`, `userInstructions` und `importantKnowledge`. Rufe nur die relevanten Schemata und Dokumentabschnitte ab. Der Eigentümer legt die Regeln in Project fest. Der Abruf des Kontexts startet keine Aufgabe.

In einer neuen Sitzung liest der Agent die aktualisierten Anweisungen aus demselben Projekt. Die Verbindungsdatei bleibt unverändert. [Zwei Sitzungen ausprobieren (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> Ein Terminal mit den Zugangsdaten des Eigentümers hat dessen Rechte. In Standalone MCP erlaubt `project_update` nur `brief`, `userInstructions` und `importantKnowledge` und erfordert eine Begründung. Beachte Zugriffsbeschränkungen. Verbinde nur vertrauenswürdige Clients. Core verschlüsselt Datenbankdateien und Sicherungen nicht.

## Documentation

Die technische Dokumentation ist auf Englisch.

| Dokument | Inhalt |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | Build aus dem Quellcode und Ablauf einer Anfrage |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | Projektkontext, Dokumente und Aufgaben |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | Suche, Speicherung und Wiederherstellung |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | Terminal, stdio und Agentensitzungen |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP, Einbettung und lokales Web |
| [`ERRORS.md`](../ERRORS.md) | Fehler, Konflikte und Wiederholungen |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | Mitwirkung und vertrauliche Sicherheitsmeldungen |
| [`CHANGELOG.md`](../../CHANGELOG.md) | Versionsgeschichte |

## Contributing

Pull Requests für Fehlerbehebungen, Tests, Dokumentation und neue Funktionen sind willkommen. Füge bei Fehlern ein reproduzierbares Beispiel bei. Jede Änderung wird vor der Übernahme geprüft.

## License

Für Quellcode, Dokumentation, Beispiele und Tests von 4DreamTeam Core gilt die [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Abhängigkeiten behalten ihre eigenen Lizenzen.

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
