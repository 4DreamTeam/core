# Work

A task combines a plan, a sequence of events and a result. You can close a simple task directly or ask someone to review a report against the agreed criteria. The [action table](HTTP.md#work) lists the exact HTTP and MCP inputs. For the local command line see [CLI](CLI.md#command-map).

## Tasks and history

Each project gives tasks consecutive permanent `item` numbers from 1. Cancelling, archiving and reopening preserve those numbers. Readers see project Work, including ordinary text in comments and reports. Keep restricted information in [Knowledge](KNOWLEDGE.md) and link it.

| Counter | Use |
| --- | --- |
| `version` | Current task state. Pass it as top-level `expectedVersion` when changing a task, including progress. Comments and references omit it and leave it unchanged. |
| `basisVersion` | Definition, dependencies and child outcomes used to judge whether a report still applies |
| `outcomeVersion` | Changes to a result or status that can affect another task's basis |
| `orderVersion` and `epicOrderVersion` | Sibling and epic ordering, independent of task versions |
| `seq` | Per-task event order. Several events can share one task version, for example automatic dependency events. |

Each activity entry identifies the event, actor, time (`at`), action, cycle and task version. Read newest first. A closed task (`done` or `cancelled`) starts a new `cycleId` when explicitly reopened with `start` and a reason. Earlier reports and decisions remain accessible. There is no arbitrary history rollback.

## Review

When `requiresReview` is omitted at creation, Core copies the [Project default](PROJECT.md#edit-project), initially false. Either explicit value wins. Changing or restoring Project leaves existing tasks unchanged.

- With optional review, `complete` closes a planned or in-progress task directly. A planned task needs no start, report or comment. You can still submit voluntarily.
- Required review needs `submit` and then `accept`. In both modes Core checks current write access, archive and task state. Start, submit, complete and accept require resolved blockers and completed prerequisites. Submit, complete, accept and cancel require children to be done or cancelled.

In a fresh private directory without external selectors try both paths. Each example assumes the previous command succeeded.

<!-- direct-review -->
```sh
4dt project init --name Review
4dt work create --title "Check wording"
4dt work complete 1 --expected-version 1
4dt work create --title "Check installation" --expected-outcome "A project opens" --acceptance-criteria '["Initialize and reopen"]' --requires-review true
4dt work start 2 --expected-version 1
4dt project resume --json
4dt work submit new 2 --expected-version 2 --result "Project opened" --verification "Initialized Review and checked the resume result" --json
4dt work read --items '[{"item":2,"read":{"type":"current_report"}}]' --json
```

Item 1 is done. Item 2 is in review at v3. A reviewer should verify the evidence and `current` flag and check `review` separately. In this demo set `report` to the returned `items[0].report.reportId`. With authority to accept the verified result run the following.

<!-- direct-accept -->
```sh
4dt work accept 2 --expected-version 3 --report-id "$report"
4dt work get 2 --json
```

For corrections use `rework` with that report ID and `feedback` while still in review. This records the decision and returns the task to `in_progress` in the same cycle. Submit a new report after rework or a basis change. For a stale report find the event that changed its basis in `activity`. `withdraw_review` returns a pending review to active work. `return_to_plan` stops active work. `cancel` closes an open task. All three require a reason.

### The same review over MCP

In a separate fresh project with no tasks, use these [tool arguments](MCP.md#tools) in order. Substitute the actual number and version if they differ. The simulated check uses the result of `project_resume` for the initialized project. The reviewer must inspect the submitted report and substitute its `reportId` before accepting.

| Tool | Arguments |
| --- | --- |
| `work_create` | `{"title":"Check release","expectedOutcome":"Project opens","acceptanceCriteria":["Read the project name"],"requiresReview":true,"clientMutationId":"release-create"}` |
| `work_execute` | `{"item":1,"expectedVersion":1,"clientMutationId":"release-start","action":{"type":"start"}}` |
| `project_resume` | `{}` |
| `work_execute` | `{"item":1,"expectedVersion":2,"clientMutationId":"release-submit","action":{"type":"submit","report":{"type":"new","result":"Project opened","verification":"Read the name with project_resume"}}}` |
| `work_get` | `{"items":[{"item":1,"read":{"type":"current_report"}}]}` |
| `work_execute` | `{"item":1,"expectedVersion":3,"clientMutationId":"release-accept","action":{"type":"accept","reportId":"REPORT_ID"}}` |

## Evidence

This example reproduces the invoice specification in the [README](../README.md#how-it-works). Start a separate, empty project in a new private directory. The card link follows the current specification. Saving the report captures the state at that instant.

<!-- evidence -->
```sh
4dt project init --name Invoices
4dt knowledge create spec --title "Invoice CSV" --body "id"
4dt knowledge update spec --expected-version 1 --body "id,total"
4dt knowledge update spec --expected-version 2 --body "id,total,currency"
4dt work create --title "Check CSV columns" --acceptance-criteria '["id,total,currency"]' --requires-review true
4dt work link 1 --key spec
4dt work start 1 --expected-version 1
4dt knowledge get spec --markdown
4dt work report 1 --expected-version 2 --result "Column order matches" --verification "Compared spec with the acceptance criterion" --materials '[{"type":"knowledge","key":"spec","label":"Invoice CSV"}]' --json
```

Read `result.reportId` into the shell variable `report`. A reviewer can then check the submitted evidence. The acceptance command below simulates that decision in the disposable project.

<!-- evidence-check -->
```sh
4dt work submit existing 1 --expected-version 3 --report-id "$report"
4dt work read --items '[{"item":1,"read":{"type":"current_report"}}]' --json
4dt work accept 1 --expected-version 4 --report-id "$report"
4dt knowledge update spec --expected-version 3 --body "id,total,currency,date"
4dt work get 1 --json
4dt knowledge references spec --json
4dt knowledge get spec --markdown
4dt work read --items '[{"item":1,"read":{"type":"current_report"}}]' --json
4dt knowledge revision spec --version 3 --markdown
```

Expect v4 with `date` from the task and v3 without it from the report. A Knowledge material stores `recordId`, state `version` and `textVersion`, supplied only by Core. This identifies what existed when the report was saved, even after delayed submission. It does not prove what the author read. If archive transitions produce state 10 with text 8, call `knowledge_activity` with `{"key":"spec","action":"get_revision","version":8}`. Use POST `/knowledge/spec/activity` with the same action and version, omitting the key, over HTTP. Historical reads leave archive state alone.

Attach `materials` to a report, comment or progress event. The default is `[]`. Supply up to 100 entries within 131,072 encoded bytes. Use `{"type":"knowledge","key":"spec"}`, `{"type":"work","item":1}` or `{"type":"url","url":"https://example.org"}` with an optional label up to 512 bytes. URLs must use HTTP or HTTPS, have a host, omit credentials and fit in 4,096 bytes. Current read access applies when saving, submitting saved evidence, deciding, reading and retrying. A hidden material appears as `{"type":"unavailable"}`.

To save evidence first through MCP, pass `{"type":"report","report":{"result":"Checked","verification":"Read spec","materials":[{"type":"knowledge","key":"spec"}]}}` as the `work_execute` action. Submit later with `{"type":"submit","report":{"type":"existing","reportId":"REPORT_ID"}}`, the actual ID, latest task version and a fresh command ID.

For a live reference use `project_relation_update` with a mutation ID and `action` set to `{"type":"add","kind":"references","from":{"type":"work","item":1},"to":{"type":"knowledge","key":"spec"}}`. Adding an active pair again returns `changed: false` and the same relation ID. To remove use `{"type":"remove","relationId":"…"}`. Read the other direction using `knowledge_read` with `view: "references"` inside a record.

## Reads

Rust clients can match [typed Work rows](RUST.md#typed-work-reads) and handle errors per selector.

`work_get` accepts 1–10 entries in `items` and returns rows in request order from one snapshot. Omit `read` for a plain card. Each explicit `read` needs `type`. For example, inspect one task after submission.

```json
{"items":[{"item":1,"read":{"type":"card","recentActivity":1}},{"item":1,"read":{"type":"current_report"}},{"item":1,"read":{"type":"blockers"}}]}
```

| Read type | Details |
| --- | --- |
| `card` | Optional `recentActivity` 1–10. Zero fails that row. `nextStep` gives guidance. The owner CLI and local HTTP include action availability. Check again at write time. |
| `plan` | Full fields and criteria. Cards omit unset values, empty labels and non-epic order data. `outcomeTruncated` signals an expected outcome over 500 characters. |
| `current_report` or `report` | Read the `report` field. The second form requires `reportId`. |
| `activity`, `reports`, `blockers` | Paged, optional `cycleId` |
| `blocker` or `blocker_answers` | Require `blockerId`. Answers are paged. |
| `dependencies`, `dependents`, `children`, `references` | Paged. A card has up to ten Knowledge keys. Read references when `knowledgeTruncated` is true. |

Different views, record IDs or cycles can repeat a task number. Changing just limit, cursor or event count does not distinguish identical views. Duplicates fail with `duplicate_work_read`. A missing task or invalid activity count can coexist with successful rows.

Use `work_find` for a literal normalized substring or filters. For terms see [search](SEARCH.md). Work lists default to 20 entries, range 1–100. Pass `nextCursor` as `after` with unchanged conditions. Restart if the snapshot changes. Reduce page or batch size after [oversized responses](MCP.md#response-limits).

- Filter with arrays `statuses` (planned, in_progress, blocked, review, done, cancelled), `priorities` and `labels`. The archive is separate, selected by `archived: true`. Omit `parent` or `assigneeUserId` for any value. Send null for roots or unassigned tasks respectively.
- `sort` can be `updated_desc` (default), `activity_desc`, `created_desc`, `priority_desc` or `manual` (requires parent, including explicit null).
- Use `{"schedule":{"type":"period","from":"2026-02-01","to":"2026-03-01"}}` for a period with exclusive end. Only the exclusive `to` may be `10000-01-01`, to include the last day of 9999. A day has 24 hours. `unscheduled` selects missing date or duration. Both accept `epicsOnly`, default false. Use `{"schedule":{"type":"epics","month":"2026-02"}}` or `month: null` for undated epics. Keep the default sort for this epic view.

A [typed list](RUST.md#typed-search-and-work-lists) exposes the same task summary, assignee and attention reasons. Literal queries additionally return the first matching field and a text excerpt. A list carries `epicOrderVersion` and, for a selected sibling group, `orderVersion` (null otherwise).

## Planning

Create a task with `work_create`, a mutation ID and a one-line `title` up to 200 characters. Set `parent` to a task number for a child. The optional plan fields are listed below. Use `work_plan` with `action.type` set to `update` and a `patch` to change them. Supply `item`, `clientMutationId` and `expectedVersion` at the top level.

- `description` and `expectedOutcome` use nonblank text up to 65,536 bytes and 120,000 encoded JSON bytes, like report and activity text. `acceptanceCriteria` takes at most 100 strings of up to 4,096 bytes each, 65,536 bytes total and 140,000 encoded bytes. Changing title, description, outcome or criteria invalidates the report basis.
- `labels` takes up to 50 distinct strings of at most 64 characters. Lists start empty and `[]` clears them. `priority` can be low, medium, high or critical. Priority changes preserve the report basis.
- `plannedStartDate` uses YYYY-MM-DD and `plannedDurationHours` a positive integer. `requiresReview` and `isEpic` are booleans. A new task defaults to a non-epic. `assigneeUserId` must be allowed by the host. An existing assignment can survive a later membership change.
- On update null clears description, expected outcome, priority, date, duration or assignee. Other omitted fields stay as they were. Reopen a closed task before changing its definition or review requirement.

Use `move` with required destination `parent` (null for root), `placement` and `expectedOrders`. Send one `{"parent":null,"version":2}`-style entry per distinct affected sibling group using its actual `orderVersion`. Placement is `{"type":"first"}`, `{"type":"last"}` or `before` or `after` with the neighbor's `item`. For `epic_move` supply `plannedStartDate` (null for unscheduled), `placement` and `expectedEpicOrderVersion`. Read the affected orders again if they conflict.

Add a dependency with `{"type":"dependency","operation":"add","dependsOn":2}`. Use `remove` to drop it. A prerequisite must reach `done`. Core checks for cycles across dependency and parent edges together. Reread related tasks after automatic changes.

## Blockers and activity

- Send `work_blocker` with an action such as `{"type":"create","blocker":{"type":"input_required","question":"Which database?"}}` or an `external` blocker with `reason` and `resolutionCondition`. To follow up on a previous blocker supply `previousBlockerId`.
- Answer a question with `answer`, `blockerId` and `body`. `resolve` defaults to false. Pass true to resolve with that answer. A separate `resolve` action requires `blockerId` and `resolution`. Dependency blockers follow prerequisite state automatically. After the last blocker clears use an explicit `start` with the new version to resume.
- A comment to `work_activity` uses `{"item":1,"clientMutationId":"c1","action":{"type":"comment","body":"Checked the build"}}`. Progress uses `{"item":1,"expectedVersion":2,"clientMutationId":"p1","action":{"type":"progress","summary":"Checked SQLite","nextStep":"Check PostgreSQL"}}`. This advances v2 to v3 and records the previous version in the event.
- Use `work_archive` with a string action `archive` or `restore`, item, expected version and mutation ID. Archive closed children first. Restore parents first.

See [transition rules](../src/work/rules.rs), [history diagnostics](ERRORS.md#diagnosing-work-history) and [executable requests](../tests/work.py).
