# Working with AI agents

Repository instructions tell agents how to connect to the project. Project instructions tell them how to work in it.

Choose **one** of these snippets for `AGENTS.md` in your own repository if your agent reads that file. A client can also use its own startup mechanism. Common rules belong in [Project](PROJECT.md#edit-project). The owner decides when to use Work, who may start a task and who accepts the result.

### CLI

<!-- agent-cli -->
```markdown
This project uses 4DreamTeam Core through the CLI.
At the start of a new session, run `4dt project resume --json`.
Check the project identity and read its context and agent instructions.
Use `4dt schema <command> --json` when you need a command's arguments.
```

The [terminal](CLI.md#choose-the-destination-before-writing) opens the selected installation directly. An agent with the owner's files and credentials has owner permissions, including all six Project fields. No MCP connection, UI or background service is needed.

### Standalone MCP

<!-- agent-mcp -->
```markdown
This project uses 4DreamTeam Core through MCP.
At the start of a new session, call `project_resume` with no arguments.
Check the project identity and read its context and agent instructions.
```

A configured [MCP 2026-07-28 stdio client](MCP.md#connect-over-stdio) can operate without a terminal session. Its tools act for the owner within the MCP contract. `project_update` permits only `brief`, `userInstructions` and `importantKnowledge` and requires a nonblank reason. An unsupported field rejects the entire command. On denial, stop and resolve permissions with the owner. Never switch interfaces to evade a restriction. Use isolation or an [authorizing host](RUST.md#host-policy) when agents need narrower access.

## First session

This exercise deliberately uses two interfaces to show a handoff. Start in a new private directory on Linux or macOS with [4dt installed](BUILDING.md#install-the-cli-from-source) and no external [database selectors](CLI.md#choose-the-destination-before-writing). Save the Standalone MCP snippet above in `AGENTS.md` once. Keep this file unchanged throughout. Act as the owner in a terminal for setup.

<!-- session-one -->
```sh
4dt project init --name Atlas --brief "Verify the release checklist" --json
4dt project update --expected-version 1 --user-instructions "List the open checks." --mutation-id initial-rule
4dt project resume --json
4dt knowledge create checklist --title Checklist --body "# Checks" --mutation-id checklist-create
4dt work create --title "Check release" --mutation-id task-create
4dt work link 1 --key checklist --mutation-id task-link
4dt project get --json
```

Record `project.projectId` and `project.actorId` from resume. Confirm that Project is at v2 and item 1 and `checklist` are both at v1. Configure the client **once** with the absolute path to the installed executable and `--sqlite`, the absolute path to `.4dt/project.sqlite` and `mcp` as three arguments. In this shell, `command -v 4dt` and `printf '%s\n' "$PWD/.4dt/project.sqlite"` locate the paths. Use the same file and credentials in both sessions.

The owner now changes the rule and pins the checklist together. Use the version returned by `project get` above. Stop and reconcile unexpected changes.

<!-- session-update -->
```sh
4dt project update --expected-version 2 --user-instructions "Read the checklist. Ask before starting a task." --important-knowledge '[{"key":"checklist","position":0}]' --mutation-id new-rule --json
```

Expect `changed: true` and version 3. Close this session. Leave both `AGENTS.md` and the client configuration alone.

## Second session

Open a fresh MCP connection in the same project with no previous conversation. Check `tools/list` for the [18 tools](MCP.md#tools). Read only the schemas needed here. Send each of the following argument objects to its named tool.

1. Call `project_resume` with no arguments.

<!-- session-resume -->
```json
{}
```

Compare the returned project and actor IDs with the trusted values from setup. Check `project.name` is Atlas, `brief` is “Verify the release checklist”, `version` is 3, and `userInstructions` is “Read the checklist. Ask before starting a task.” The first important document is `checklist` at v1. `work` shows item 1 as planned. Stop on an identity mismatch.

2. Read the card and references with `work_get`.

<!-- session-task -->
```json
{"items":[{"item":1},{"item":1,"read":{"type":"references"}}]}
```

3. Inspect the outline with `knowledge_read`. Verify that the linked document has a section named Checks at v1.

<!-- session-outline -->
```json
{"records":[{"key":"checklist","body":"outline"}]}
```

4. Ask `knowledge_read` for just that section with the observed version.

<!-- session-section -->
```json
{"records":[{"key":"checklist","body":{"expectedVersion":1,"sections":["Checks"]}}]}
```

The section contains `# Checks`. No task was started. On a later run, use current versions and [read the affected state again](ERRORS.md#safe-retries) after a conflict. The [test](../tests/docs.py) exercises a real CLI and a new stdio process with temporary data. It checks what Core returns. Whether a particular AI client loads a file, follows instructions or forwards tool data depends on that client.
