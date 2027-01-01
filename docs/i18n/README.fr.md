<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../.github/assets/header-dark.png">
    <img src="../../.github/assets/header-light.png" width="256" height="64" alt="4DreamTeam Core">
  </picture>
</h1>

<p align="center">
  <strong>Contexte, connaissances et tâches partagés entre personnes et agents IA</strong>
</p>

<p align="center">
  <a href="https://github.com/4dreamteam/core/actions/workflows/check.yml"><img src="https://img.shields.io/github/actions/workflow/status/4dreamteam/core/check.yml?branch=main&amp;event=push&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="CI"></a>
  <a href="https://github.com/4dreamteam/core/releases"><img src="https://img.shields.io/github/v/release/4dreamteam/core?label=release&amp;color=1676b6&amp;logo=github" alt="GitHub Release"></a>
  <a href="../../docs/BUILDING.md#setup"><img src="https://img.shields.io/badge/rust-1.94%2B-b65322?logo=rust&amp;logoColor=white" alt="Rust 1.94+"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-4065ae" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="#getting-started">Démarrage rapide</a> ·
  <a href="#components">Composants</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#storage">Stockage</a> ·
  <a href="#integration">Intégration</a> ·
  <a href="#working-with-ai-agents">AI</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.es.md">Español</a> · <a href="README.pt-BR.md">Português (Brasil)</a> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <strong>Français</strong> · <a href="README.ru.md">Русский</a>
</p>

---

**4DreamTeam Core** est une bibliothèque Rust et une application locale pour les équipes qui travaillent avec des agents IA. Core réunit les décisions, les documents et les tâches avec leur historique. Intégrez-le à votre application, utilisez la ligne de commande ou connectez un agent via le protocole MCP (Model Context Protocol).

## Why 4DreamTeam Core?

Pour reprendre une tâche, il faut connaître les décisions prises, les exigences en vigueur lors de la validation et le travail restant. Core conserve ces informations dans le projet. Un nouveau membre ou un agent peut ainsi retrouver les décisions et les versions pertinentes des documents sans avoir accès aux conversations précédentes.

## Components

| Composant | Rôle | Documentation (EN) | Code source |
| :--- | :--- | :--- | :--- |
| **Project** | Nom, description, langue, consignes aux agents, documents importants et paramètres partagent un historique commun. | [`PROJECT.md`](../PROJECT.md) | [`src/project.rs`](../../src/project.rs) |
| **Knowledge** | Documents Markdown, sections, liens, droits, versions, archivage, import et export. | [`KNOWLEDGE.md`](../KNOWLEDGE.md) | [`src/knowledge/mod.rs`](../../src/knowledge/mod.rs) |
| **Work** | Tâches, sous-tâches, dépendances, blocages, critères de validation, rapports et revues. | [`WORK.md`](../WORK.md) | [`src/work/mod.rs`](../../src/work/mod.rs) |
| **Search** | Recherche par expression, tolérance aux fautes de frappe et analyse des formes de mots en anglais et en russe. Seuls les tâches et documents accessibles apparaissent. | [`SEARCH.md`](../SEARCH.md) | [`src/search/mod.rs`](../../src/search/mod.rs) |
| **Storage** | Fichiers du projet, diagnostics, sauvegardes et restauration. | [`STORAGE.md`](../STORAGE.md) | [`src/storage.rs`](../../src/storage.rs) |
| **CLI** | Commandes locales pour les personnes et les agents. | [`CLI.md`](../CLI.md) | [`src/cli/mod.rs`](../../src/cli/mod.rs) |
| **MCP** | 18 outils via stdio (2026-07-28). | [`MCP.md`](../MCP.md) | [`src/mcp.rs`](../../src/mcp.rs) |
| **HTTP** | Gestionnaires Axum communs. | [`HTTP.md`](../HTTP.md) | [`src/web_api/mod.rs`](../../src/web_api/mod.rs) |
| **Rust** | Applications locales et intégration dans une application. | [`RUST.md`](../RUST.md) | [`src/lib.rs`](../../src/lib.rs) |
| **Web** | Serveur sur l’interface de bouclage avec les ressources de l’interface utilisateur. | [`WEB.md`](../WEB.md) | [`src/web/mod.rs`](../../src/web/mod.rs) |

## How it works

Une équipe développe un export de factures au format CSV. La version 3 de la spécification définit les colonnes obligatoires et leur ordre.

1. Une **développeuse** associe la spécification à la tâche et définit les critères de validation.
2. Un **agent** appelle `project_resume`, ouvre la tâche et lit la section utile.
3. La **personne responsable** soumet les résultats des tests et la spécification pour revue. Core enregistre la version du document lors de la sauvegarde du rapport.
4. La **personne chargée de la revue** valide le travail. Plus tard, l’équipe ajoute une colonne à la spécification.

| Origine du lien | Version visible avec les droits de lecture |
| :--- | :--- |
| Tâche | **v4** — exigences actuelles pour la prochaine modification |
| Rapport validé | **v3** — exigences consignées dans le rapport |

Les tâches courantes peuvent être clôturées directement. Rendez la revue obligatoire pour une tâche ou par défaut pour les nouvelles tâches du projet.

[Exécuter l’exemple (EN)](../WORK.md#evidence)

## Architecture

La CLI, MCP et HTTP utilisent les mêmes opérations que les applications Rust. L’hôte définit le projet et les droits de l’appelant. Le moteur vérifie les commandes dans ce contexte.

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
<summary><strong>Suivre une commande dans le code source</strong></summary>

| Étape | Fichiers à consulter |
| :--- | :--- |
| Recevoir une requête CLI, MCP ou HTTP | [`src/main.rs`](../../src/main.rs), [`src/cli/`](../../src/cli), [`src/mcp.rs`](../../src/mcp.rs), [`src/web_api/`](../../src/web_api) |
| Valider les paramètres | [`src/input.rs`](../../src/input.rs), [`src/contracts.rs`](../../src/contracts.rs) |
| Appliquer la politique d’accès | [`src/host.rs`](../../src/host.rs), [`src/lib.rs`](../../src/lib.rs) |
| Exécuter la commande et enregistrer le résultat | [`src/transaction.rs`](../../src/transaction.rs) |
| Actualiser l’index | [`src/search/index.rs`](../../src/search/index.rs) |
| Vérifier le stockage ou restaurer le projet | [`src/storage.rs`](../../src/storage.rs), [`src/schema.sql`](../../src/schema.sql), [`src/maintenance/`](../../src/maintenance) |

Si une tâche ne peut pas être clôturée, commencez par [`src/work/rules.rs`](../../src/work/rules.rs). La fiche de tâche et la commande de clôture appliquent les mêmes règles.

</details>

## Storage

Choisissez où conserver le projet.

- **SQLite** — Un fichier local. SQLite est intégré et ne demande aucun serveur distinct.
- **PostgreSQL** — Une base dédiée sur un serveur existant. Le programme local `4dt` se connecte via localhost ou un socket Unix.

Les deux options proposent les mêmes opérations sur les projets, les documents et les tâches, avec historique, contrôle des accès concurrents, recherche, diagnostic et restauration.

### SQLite ↔ PostgreSQL

Le format commun de sauvegarde permet une migration **dans les deux sens**. Partez d’un fichier local, passez à PostgreSQL puis restaurez le projet dans un nouveau fichier SQLite. Les identifiants, numéros de tâche, liens, archives et historiques sont conservés.

Suspendez les écritures, créez une sauvegarde avec `4dt storage backup`, vérifiez-la avec `4dt storage verify` puis exécutez `4dt storage restore` sur une destination vide. Lancez `4dt storage doctor` et comparez les données avant de rediriger les clients.

Le test dans [`tests/recovery.py`](../../tests/recovery.py) compare toutes les tables avant et après un aller-retour **SQLite → PostgreSQL → SQLite**.

> [!TIP]
> L’export Knowledge transfère le contenu actuel des documents et leurs liens. Les nouveaux documents commencent à la version 1. Utilisez une sauvegarde complète pour conserver tout l’historique du projet.

## Design Principles

**Single Source of Truth** · La fiche de tâche et la commande déterminent les actions possibles à partir de la même règle.

**Explicit Contracts** · Chaque argument a une seule source. Core refuse les champs inconnus et les paramètres contradictoires.

**Host-Controlled Access** · L’hôte identifie l’appelant et le projet. Les droits actuels régissent aussi l’accès aux anciennes versions.

**Optimistic Concurrency** · En cas de conflit, les modifications des autres sont préservées. Relisez l’état actuel avant de décider comment procéder.

**Safe Retries** · Si la réponse se perd, renvoyez la même commande avec le même `clientMutationId`. Le changement ne sera appliqué qu’une fois.

**Transactional Integrity** · Les données, l’historique et l’index sont mis à jour ou annulés ensemble.

**Versioned History** · La tâche renvoie au document actuel. Le rapport conserve son identifiant et sa version.

**Storage Independence** · Le modèle de données et les contrats restent identiques. Connectez l’application au projet restauré.

**Embeddable Core** · La bibliothèque fonctionne sans interface web, service cloud ni dépendance à un fournisseur d’IA particulier.

**Interface Parity** · Les personnes et les agents peuvent suivre le même cycle de travail dans toute interface prise en charge, dans la limite de leurs droits. L’administration et les fonctions de l’hôte peuvent varier.

**Agent Instructions** · Les instructions du dépôt indiquent aux agents comment se connecter au projet. Celles du projet leur indiquent comment y travailler.

**Behavioral Testing** · Chaque test protège une exigence actuelle du produit. Il détecte les écarts et continue de réussir si la mise en œuvre change sans affecter cette exigence.

## Integration

Le paquet Cargo `fourdt-core` s’importe sous le nom `fourdt_core` dans Rust. L’exécutable s’appelle `4dt`.

| Objectif | Options Cargo | Fonctions |
| :--- | :--- | :--- |
| Intégrer Core | `--no-default-features` | API Rust, stockage, opérations métier et contrôles d’intégrité |
| Connecter un agent local | Par défaut | CLI et 18 outils MCP via stdio |
| Ajouter une API HTTP | `--no-default-features --features web-api` | Gestionnaires Axum communs et interface hôte |
| Lancer l’application web locale | `--features web` | Serveur HTTP et interface compatible fournie à la compilation |

[Exécutez les exemples en Rust (EN)](../RUST.md#run-a-complete-application) pour essayer une application locale ou une application hôte qui définit ses propres règles d’accès.

## Getting Started

[Compiler sous Linux, macOS et Windows](../BUILDING.md) (EN)

Core 0.1.0 se compile à partir des sources. Installez la version stable de Rust, Cargo, un compilateur C et les outils de compilation natifs. Sous Linux ou macOS, installez la CLI depuis la racine de Core et créez un nouveau répertoire privé. Vérifiez que le répertoire bin de Cargo figure dans PATH. Arrêtez-vous en cas d’erreur.

```sh
cargo install --path . --locked
4dt --version
mkdir -m 700 "$HOME/my-4dt-demo" && cd "$HOME/my-4dt-demo"
```

La CLI fonctionne sans serveur, interface graphique, compte cloud ni MCP. Vérifiez que `4dt --version` affiche `4dt 0.1.0`. Exécutez les commandes dans le nouveau répertoire sans définir `FOURDT_SQLITE` ni `FOURDT_POSTGRES` afin que l’exemple [utilise sa propre base de données](../CLI.md#choose-the-destination-before-writing).

<!-- cli-start -->
```sh
4dt project init --name "My Application"
4dt project resume --json
printf '# Example\nFile contents\n' | 4dt knowledge create overview --title "Project Overview" --file -
4dt work create --title "Review project architecture"
4dt work list --json
```

Vous obtenez le projet `My Application`, le document `overview` et la tâche 1 planifiée. La base se trouve dans `.4dt/project.sqlite`. Pour Windows, consultez les instructions de compilation. L’exemple a été testé sous Linux x86-64.

## Working with AI Agents

Choisissez un mode de connexion pour le fichier `AGENTS.md` de votre dépôt. Chacun fonctionne de manière autonome.

**[CLI (EN)](../CLI.md)**

```markdown
Ce projet utilise 4DreamTeam Core via la CLI.
Au début de chaque session, exécutez `4dt project resume --json`.
Vérifiez l’identité du projet et lisez son contexte et les consignes aux agents.
Utilisez `4dt schema <command> --json` pour consulter les arguments d’une commande.
```

**[MCP Standalone · 2026-07-28 (EN)](../MCP.md#connect-over-stdio)**

```markdown
Ce projet utilise 4DreamTeam Core via MCP.
Au début de chaque session, appelez `project_resume` sans argument.
Vérifiez l’identité du projet et lisez son contexte et les consignes aux agents.
```

Vérifiez `projectId` et lisez `brief`, `userInstructions` et `importantKnowledge`. Consultez uniquement les schémas et les sections utiles. Le propriétaire définit les règles dans Project. La lecture du contexte ne démarre aucune tâche.

Lors d’une nouvelle session, l’agent lit les consignes mises à jour dans le même projet, sans modifier le fichier de connexion. [Essayer les deux sessions (EN)](../AI-AGENTS.md#first-session)

> [!IMPORTANT]
> Un terminal disposant des identifiants du propriétaire a ses droits. Dans Standalone MCP, `project_update` accepte uniquement `brief`, `userInstructions` et `importantKnowledge` et exige un motif. Respectez les restrictions d’accès. Connectez uniquement des clients de confiance. Core ne chiffre ni les fichiers de la base ni les sauvegardes.

## Documentation

La documentation technique est en anglais.

| Document | Contenu |
| :--- | :--- |
| [`BUILDING.md`](../BUILDING.md) · [`ARCHITECTURE.md`](../ARCHITECTURE.md) | Compilation et traitement des requêtes |
| [`PROJECT.md`](../PROJECT.md) · [`KNOWLEDGE.md`](../KNOWLEDGE.md) · [`WORK.md`](../WORK.md) | Contexte du projet, documents et tâches |
| [`SEARCH.md`](../SEARCH.md) · [`STORAGE.md`](../STORAGE.md) | Recherche, stockage et restauration |
| [`CLI.md`](../CLI.md) · [`MCP.md`](../MCP.md) · [`AI-AGENTS.md`](../AI-AGENTS.md) | Terminal, stdio et sessions des agents |
| [`HTTP.md`](../HTTP.md) · [`RUST.md`](../RUST.md) · [`WEB.md`](../WEB.md) | HTTP, intégration et Web local |
| [`ERRORS.md`](../ERRORS.md) | Erreurs, conflits et nouvelles tentatives |
| [`CONTRIBUTING.md`](../../.github/CONTRIBUTING.md) · [`SECURITY.md`](../../.github/SECURITY.md) | Contributions et signalement confidentiel de failles |
| [`CHANGELOG.md`](../../CHANGELOG.md) | Historique des versions |

## Contributing

Les pull requests pour les correctifs, tests, améliorations de la documentation et nouveautés sont les bienvenues. Joignez un exemple reproduisant le problème corrigé. Chaque modification est examinée avant intégration.

## License

Le code, la documentation, les exemples et les tests de 4DreamTeam Core sont distribués sous licence [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Les dépendances conservent leurs propres licences.

[LICENSE](../../LICENSE) · [NOTICE](../../NOTICE)

Copyright 2026 4DreamTeam contributors
