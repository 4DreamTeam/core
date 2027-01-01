//! Exercise typed writes and exact retries without inspecting serialized answers.
use super::*;
use fourdt_core::{KnowledgeChange as K, MutationOutcome as O, WorkChange as W, project::Field};
use knowledge::Mutation as Doc;
use work::{Archive, Blocker, Execute, Mutation as M, Status};

async fn twice(e: &Engine, id: &str, make: impl Fn() -> Command) -> Result<O> {
    let first = e.mutate(id, make()).await?;
    assert!(!first.replayed);
    let second = e.mutate(id, make()).await?;
    assert!(second.replayed);
    assert_eq!(second.outcome, first.outcome);
    Ok(first.outcome)
}

async fn documents(e: &Engine) -> Result<()> {
    let update = |version| Command::UpdateProject {
        version,
        reason: "context".into(),
        patch: ProjectPatch {
            brief: Some("brief".into()),
            ..Default::default()
        },
    };
    let O::UpdateProject(p) = twice(e, "update", || update(1)).await? else {
        panic!()
    };
    assert!(p.changed && p.version == 2 && p.changed_fields == [Field::Brief]);
    let O::UpdateProject(p) = twice(e, "same", || update(2)).await? else {
        panic!()
    };
    assert!(!p.changed && p.version == 2 && p.changed_fields.is_empty());
    let stale = e.mutate("stale", update(1)).await.unwrap_err();
    assert_eq!(Failure::from(&stale).code, "version_conflict");
    let plan = e.project_restore_preview(2, 1).await?;
    let O::RestoreProject(p) = twice(e, "restore", || Command::RestoreProject {
        version: 2,
        source: 1,
        token: plan.token.clone(),
        reason: "original".into(),
        return_archived: false,
    })
    .await?
    else {
        panic!()
    };
    assert!(p.changed && p.version == 3 && p.changed_fields == [Field::Brief]);
    for key in ["root", "leaf"] {
        let O::Knowledge(K::Create(d)) = twice(e, key, || {
            Command::Knowledge(Doc::Create {
                record: knowledge::Record {
                    key: key.into(),
                    title: key.into(),
                    ..Default::default()
                },
                parents: vec![],
            })
        })
        .await?
        else {
            panic!()
        };
        assert_eq!((d.key.as_str(), d.version), (key, 1));
    }
    let O::Knowledge(K::Update(d)) = twice(e, "edit", || {
        Command::Knowledge(Doc::Update {
            key: "leaf".into(),
            version: 1,
            patch: knowledge::Patch {
                title: Some("changed".into()),
                ..Default::default()
            },
            reason: "new".into(),
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(d.version, 2);
    let O::Knowledge(K::RestoreRevision(d)) = twice(e, "revision", || {
        Command::Knowledge(Doc::RestoreRevision {
            key: "leaf".into(),
            version: 2,
            source: 1,
            reason: "original".into(),
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(d.version, 3);
    for (add, v) in [(true, 0), (false, 1)] {
        let O::Knowledge(K::Link(l)) = twice(e, if add { "add" } else { "remove" }, || {
            Command::Knowledge(Doc::Link {
                key: "leaf".into(),
                parent: "root".into(),
                add,
                version: v,
            })
        })
        .await?
        else {
            panic!()
        };
        assert_eq!(
            (
                l.key.as_str(),
                l.parent_key.as_str(),
                l.active,
                l.edge_version
            ),
            ("leaf", "root", add, v + 1)
        );
    }
    let token = e.archive_preview("leaf", 3).await?.token;
    let O::Knowledge(K::Archive(a)) = twice(e, "archive", || {
        Command::Knowledge(Doc::Archive {
            key: "leaf".into(),
            version: 3,
            confirm: None,
            token: token.clone(),
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(
        (a.archived_count, a.removed_link_count, a.project_version),
        (1, 0, None)
    );
    let O::Knowledge(K::Restore(d)) = twice(e, "back", || {
        Command::Knowledge(Doc::Restore {
            key: "leaf".into(),
            version: 4,
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(d.version, 5);
    Ok(())
}

async fn tasks(e: &Engine) -> Result<()> {
    let original = twice(e, "task", || task("First")).await?;
    assert!(
        matches!(&original,O::Work(W::Create{task,requires_review:false}) if task.item==1 && task.version==1 && task.status==Status::Planned)
    );
    let link = || {
        Command::Work(M::Relation(work::Relation::Add {
            from: work::Source::Work { item: 1 },
            to: work::Target::Knowledge { key: "root".into() },
            kind: work::Kind::References,
        }))
    };
    let O::Work(W::Relation(r)) = twice(e, "ref", link).await? else {
        panic!()
    };
    assert!(r.changed);
    let O::Work(W::Relation(noop)) = twice(e, "existing", link).await? else {
        panic!()
    };
    assert!(!noop.changed && noop.relation_id == r.relation_id);
    let O::Work(W::Relation(removed)) = twice(e, "unlink", || {
        Command::Work(M::Relation(work::Relation::Remove {
            relation_id: r.relation_id.clone(),
        }))
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(removed, r);
    let O::Work(W::Activity(t)) = twice(e, "comment", || {
        Command::Work(M::Activity {
            item: 1,
            action: work::Activity::Comment {
                body: "note".into(),
                materials: vec![],
            },
        })
    })
    .await?
    else {
        panic!()
    };
    assert!(t.changed && t.version == 1);
    let O::Work(W::BlockerCreated {
        task: t,
        blocker_id,
    }) = twice(e, "ask", || {
        Command::Work(M::Blocker {
            item: 1,
            expected_version: 1,
            action: Blocker::Create {
                blocker: work::Obstacle::InputRequired {
                    question: "Ready?".into(),
                },
                previous_blocker_id: None,
            },
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(t.status, Status::Blocked);
    let O::Work(W::Blocker(t)) = twice(e, "answer", || {
        Command::Work(M::Blocker {
            item: 1,
            expected_version: 2,
            action: Blocker::Answer {
                blocker_id: blocker_id.clone(),
                body: "yes".into(),
                resolve: true,
            },
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(t.version, 3);
    let O::Work(W::Execute(t)) = twice(e, "resume", || {
        Command::Work(M::Execute {
            item: 1,
            expected_version: 3,
            action: Execute::Start { reason: None },
        })
    })
    .await?
    else {
        panic!()
    };
    assert_eq!(t.status, Status::InProgress);
    let O::Work(W::Execute(t)) = twice(e, "finish", || {
        Command::Work(M::Execute {
            item: 1,
            expected_version: 4,
            action: Execute::Complete { comment: None },
        })
    })
    .await?
    else {
        panic!()
    };
    assert!(matches!(t.result, Some(work::TaskResult::Completed(None))));
    for (v, hide) in [(5, true), (6, true), (6, false)] {
        let O::Work(w) = twice(e, &format!("archive-{v}-{hide}"), || {
            Command::Work(M::Archive {
                item: 1,
                expected_version: v,
                action: if hide {
                    Archive::Archive
                } else {
                    Archive::Restore
                },
            })
        })
        .await?
        else {
            panic!()
        };
        match w {
            W::ArchiveUnchanged(t) => assert!(v == 6 && hide && !t.changed && t.version == 6),
            W::Archive { task: t, archived } => {
                assert!(t.changed && archived == hide && t.version == v + 1 && !(hide && v == 6))
            }
            _ => panic!(),
        }
    }
    let replay = e.mutate("task", task("First")).await?;
    assert!(replay.replayed && replay.outcome == original);
    Ok(())
}

pub(super) async fn exercise(core: &Core) -> Result<()> {
    let s = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &s, "Commands").await?;
    let e = core.scope(s.clone());
    documents(&e).await?;
    tasks(&e).await?;
    e.mutate(
        "new-summary",
        Command::Knowledge(Doc::Create {
            record: knowledge::Record {
                key: "summary".into(),
                title: "Note".into(),
                ..Default::default()
            },
            parents: vec![],
        }),
    )
    .await?;
    patches(&e, s.actor_id()).await?;
    verify(core, &s).await?;
    println!("PASS typed Project, Knowledge, Work and exact retries after state changes");
    Ok(())
}

pub(super) async fn receipts(core: &Core, s: &Scope) -> Result<Vec<String>> {
    core.host_transaction(false, async |c| {
        Ok(
            query_scalar("SELECT data FROM journal WHERE project=$1 ORDER BY id")
                .bind(s.project_id())
                .fetch_all(c)
                .await?,
        )
    })
    .await
}

pub(super) async fn atomic(core: &Core, db: &Database) -> Result<()> {
    let scope = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    let s = &scope;
    provision(core, s, "Atomic").await?;
    let before = verify(core, s).await?;
    for fault in [Fault::Effects, Fault::Record] {
        let log = Log {
            scope: s,
            id: "same",
            fault,
        };
        let err = core
            .mutate_with(s, log.id, task("only"), &log)
            .await
            .unwrap_err();
        match log.fault {
            Fault::Effects => {
                let f = Failure::from(&err);
                assert!(f.retryable && f.code == "storage_unavailable");
            }
            Fault::Record => assert!(err.is_host()),
            Fault::None => unreachable!(),
        }
        assert_eq!(snapshot(core, s).await?, Snapshot("Atomic".into(), 0));
        assert_eq!(verify(core, s).await?, before);
        assert!(receipts(core, s).await?.is_empty());
    }
    let peer = Core::open(db.clone(), Members).await?;
    let (a, b) = tokio::try_join!(
        write(core, s, "only", false),
        write(&peer, s, "only", false)
    )?;
    assert_ne!(a.replayed, b.replayed);
    assert_eq!(a.outcome, b.outcome);
    let committed = verify(core, s).await?;
    assert_eq!(committed.activity, 1);
    assert_eq!(committed.next_item, 2);
    let rows = receipts(core, s).await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(snapshot(core, s).await?, Snapshot("Atomic".into(), 1));
    // The host stores opaque bytes. Damage a copy at the persistence boundary.
    for damaged in [
        rows[0].replace("\"requiresReview\":false", "\"requiresReview\":null"),
        rows[0].replace("\"result\":null", "\"extra\":null"),
        rows[0].replace("\"version\":1", "\"version\":42"),
        rows[0].replace("\"replayed\":false", "\"replayed\":true"),
    ] {
        assert_ne!(damaged, rows[0]);
        core.host_transaction(true, async |c| {
            query("UPDATE journal SET data=$1 WHERE project=$2")
                .bind(&damaged)
                .bind(s.project_id())
                .execute(c)
                .await?;
            Ok(())
        })
        .await?;
        let err = write(core, s, "only", false).await.unwrap_err();
        assert_eq!(Failure::from(&err).code, "invalid_receipt_result");
        assert_eq!(receipts(core, s).await?, [damaged]);
        assert_eq!(verify(core, s).await?, committed);
        assert_eq!(snapshot(core, s).await?, Snapshot("Atomic".into(), 1));
    }
    core.host_transaction(true, async |c| {
        query("UPDATE journal SET data=$1 WHERE project=$2")
            .bind(&rows[0])
            .bind(s.project_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    let log = Log {
        scope: s,
        id: "lost",
        fault: Fault::None,
    };
    // Lose the reply only after Core returns successfully, then reopen.
    drop(core.mutate_with(s, log.id, task("lost"), &log).await?);
    let after = verify(core, s).await?;
    let saved = receipts(core, s).await?;
    let reopened = Core::open(db.clone(), Members).await?;
    let retry = reopened.mutate_with(s, log.id, task("lost"), &log).await?;
    assert!(retry.replayed && matches!(retry.outcome,O::Work(W::Create{task,..}) if task.item==2));
    assert_eq!(after.activity, 2);
    assert_eq!(verify(core, s).await?, after);
    assert_eq!(saved.len(), 2);
    assert_eq!(receipts(core, s).await?, saved);
    assert_eq!(snapshot(core, s).await?, Snapshot("Atomic".into(), 2));
    println!(
        "PASS effects and journal rollback, concurrent retry, damaged receipts and lost reply"
    );
    Ok(())
}

async fn patches(e: &Engine, actor: &str) -> Result<()> {
    use work::{Activity, Patch, Plan, Priority, Read, Request, TaskResult, WorkView};
    let item = 2;
    let O::Work(W::Create { task, .. }) = twice(e, "second", || task("Second")).await? else {
        panic!()
    };
    assert_eq!((task.item, task.version), (item, 1));
    let edit = |expected_version, patch| {
        Command::Work(M::Plan {
            item,
            expected_version,
            action: Plan::Update { patch },
        })
    };
    let set = || Patch {
        assignee_user_id: Some(Some(actor.into())),
        description: Some(Some("Detail".into())),
        expected_outcome: Some(Some("Done".into())),
        planned_start_date: Some(Some("2027-02-03".into())),
        planned_duration_hours: Some(Some(8)),
        priority: Some(Some(Priority::High)),
        ..Default::default()
    };
    let O::Work(W::Plan(t)) = twice(e, "set", || edit(1, set())).await? else {
        panic!()
    };
    assert!(t.changed && t.item == item && t.version == 2);
    let title = || Patch {
        title: Some("Revised".into()),
        ..Default::default()
    };
    let conflict = e.mutate("stale-task", edit(1, title())).await.unwrap_err();
    assert_eq!(
        conflict.version_target(),
        Some(fourdt_core::error::VersionTarget::Task)
    );
    assert_eq!(conflict.current_version(), Some(2));
    twice(e, "title", || edit(2, title())).await?;
    let read = async |read| {
        Ok::<_, Error>(
            e.work_get(vec![Request {
                item,
                read: Some(read),
            }])
            .await?
            .remove(0)
            .result
            .unwrap(),
        )
    };
    let WorkView::Plan(p) = read(Read::Plan).await? else {
        panic!()
    };
    assert_eq!((p.item, p.version, p.title.as_str()), (2, 3, "Revised"));
    assert_eq!(p.assignee_user_id.as_deref(), Some(actor));
    assert_eq!(p.description.as_deref(), Some("Detail"));
    assert_eq!(p.expected_outcome.as_deref(), Some("Done"));
    assert_eq!(p.planned_start_date.as_deref(), Some("2027-02-03"));
    assert_eq!(p.planned_duration_hours, Some(8));
    assert_eq!(p.priority, Some(Priority::High));
    let clear = || Patch {
        assignee_user_id: Some(None),
        description: Some(None),
        expected_outcome: Some(None),
        planned_start_date: Some(None),
        planned_duration_hours: Some(None),
        priority: Some(None),
        ..Default::default()
    };
    twice(e, "clear", || edit(3, clear())).await?;
    let WorkView::Plan(p) = read(Read::Plan).await? else {
        panic!()
    };
    assert!(
        p.assignee_user_id.is_none()
            && p.description.is_none()
            && p.expected_outcome.is_none()
            && p.planned_start_date.is_none()
            && p.planned_duration_hours.is_none()
            && p.priority.is_none()
    );
    let progress = |expected_version| {
        Command::Work(M::Activity {
            item,
            action: Activity::Progress {
                expected_version,
                summary: "Ready".into(),
                next_step: None,
                materials: vec![],
            },
        })
    };
    let err = e.mutate("old-progress", progress(3)).await.unwrap_err();
    assert_eq!(
        (err.code(), err.current_version()),
        ("version_conflict", Some(4))
    );
    let O::Work(W::Activity(t)) = twice(e, "progress", || progress(4)).await? else {
        panic!()
    };
    assert_eq!(t.version, 5);
    let execute = |expected_version, action| {
        Command::Work(M::Execute {
            item,
            expected_version,
            action,
        })
    };
    twice(e, "begin", || execute(5, Execute::Start { reason: None })).await?;
    let O::Work(W::Execute(saved)) = twice(e, "report", || {
        execute(
            6,
            Execute::Report {
                report: work::Report {
                    result: "Ready".into(),
                    verification: "Inspected".into(),
                    materials: vec![],
                },
            },
        )
    })
    .await?
    else {
        panic!()
    };
    let Some(TaskResult::Reported(pointer)) = &saved.result else {
        panic!()
    };
    assert!(pointer.current);
    let O::Work(W::Plan(same)) = twice(e, "unchanged", || edit(saved.version, title())).await?
    else {
        panic!()
    };
    assert!(!same.changed);
    assert_eq!(
        (
            same.version,
            same.basis_version,
            same.outcome_version,
            &same.result
        ),
        (
            saved.version,
            saved.basis_version,
            saved.outcome_version,
            &saved.result
        )
    );
    let WorkView::Report(report) = read(Read::CurrentReport).await? else {
        panic!()
    };
    assert!(report.current && report.report_id == pointer.report_id);
    let err = e
        .mutate("unchanged", edit(saved.version, set()))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "idempotency_conflict");
    let WorkView::Plan(p) = read(Read::Plan).await? else {
        panic!()
    };
    assert_eq!((p.version, p.result), (saved.version, saved.result));

    for (version, summary, expected) in [
        (1, Some(Some("short".into())), Some("short")),
        (2, None, Some("short")),
        (3, Some(None), None),
    ] {
        let O::Knowledge(K::Update(d)) = twice(e, &format!("summary-{version}"), || {
            Command::Knowledge(Doc::Update {
                key: "summary".into(),
                version,
                reason: "Revise".into(),
                patch: knowledge::Patch {
                    summary: summary.clone(),
                    title: Some(format!("Note {version}")),
                    ..Default::default()
                },
            })
        })
        .await?
        else {
            panic!()
        };
        assert_eq!(d.version, version + 1);
        assert_eq!(
            e.knowledge_revision(&d.key, d.version)
                .await?
                .record
                .summary
                .as_deref(),
            expected
        );
    }
    let empty = e
        .mutate(
            "same-summary",
            Command::Knowledge(Doc::Update {
                key: "summary".into(),
                version: 4,
                reason: String::new(),
                patch: knowledge::Patch {
                    summary: Some(None),
                    ..Default::default()
                },
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(empty.code(), "empty_change");
    let knowledge::ReadResult::Root(list) = e.knowledge_read(Default::default()).await? else {
        panic!()
    };
    assert!(
        list.records
            .iter()
            .any(|r| r.key == "summary" && r.version == 4 && r.summary.is_none())
    );
    println!("PASS named task/version, progress, clear/keep/set, no-op report and exact retries");
    Ok(())
}
