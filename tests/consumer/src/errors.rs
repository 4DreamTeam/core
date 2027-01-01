//! Test the same decisions a host makes before serializing a response.
use super::*;
use fourdt_core::error::{Kind, VersionTarget as Target};
use knowledge::Mutation as Note;
use work::{Mutation as Task, Placement, Plan};

fn check(error: &Error, code: &str, kind: Kind, counter: Option<(Target, i64)>) {
    assert_eq!(error.code(), code);
    assert_eq!(error.kind(), kind);
    assert_eq!(error.retryable(), kind == Kind::Temporary);
    assert_eq!(error.version_target(), counter.map(|c| c.0));
    assert_eq!(error.current_version(), counter.map(|c| c.1));
    assert!(std::error::Error::source(error).is_none());
}

async fn stale(e: &Engine, cmd: Command, target: Target, version: i64) {
    let err = e.mutate("rejected", cmd).await.unwrap_err();
    let code = match target {
        Target::Order => "order_conflict",
        Target::EpicOrder => "epic_order_conflict",
        _ => "version_conflict",
    };
    check(&err, code, Kind::Conflict, Some((target, version)));
}

async fn conflicts(e: &Engine) -> Result<()> {
    let update = |version, brief: &str| Command::UpdateProject {
        version,
        reason: "context".into(),
        patch: ProjectPatch {
            brief: Some(brief.into()),
            ..Default::default()
        },
    };
    // Simulate a lost reply by discarding it. Retry with every argument unchanged.
    e.mutate("lost", update(1, "peer")).await?;
    let replay = e.mutate("lost", update(1, "peer")).await?;
    assert!(replay.replayed);
    assert!(matches!(replay.outcome,MutationOutcome::UpdateProject(p) if p.version==2));
    let reused = e.mutate("lost", update(1, "draft")).await.unwrap_err();
    check(&reused, "idempotency_conflict", Kind::Conflict, None);
    stale(e, update(1, "draft"), Target::Project, 2).await;
    let current = e.project().await?;
    assert_eq!(current.brief, "peer");
    let revised = e
        .mutate("reviewed", update(current.version, "peer and draft"))
        .await?;
    assert!(!revised.replayed);
    let saved = e.project().await?;
    assert_eq!((saved.version, saved.brief.as_str()), (3, "peer and draft"));

    for key in ["parent", "child"] {
        e.mutate(
            key,
            Command::Knowledge(Note::Create {
                record: knowledge::Record {
                    key: key.into(),
                    title: key.into(),
                    ..Default::default()
                },
                parents: vec![],
            }),
        )
        .await?;
    }
    stale(
        e,
        Command::Knowledge(Note::Update {
            key: "child".into(),
            version: 2,
            reason: "edit".into(),
            patch: knowledge::Patch {
                title: Some("draft".into()),
                ..Default::default()
            },
        }),
        Target::Document,
        1,
    )
    .await;
    let edge = |add, version| {
        Command::Knowledge(Note::Link {
            key: "child".into(),
            parent: "parent".into(),
            add,
            version,
        })
    };
    let missing = e.mutate("none", edge(false, 1)).await.unwrap_err();
    check(&missing, "version_conflict", Kind::Conflict, None);
    e.mutate("edge", edge(true, 0)).await?;
    stale(e, edge(false, 2), Target::Edge, 1).await;
    e.mutate(
        "epic",
        Command::Work(Task::Create(work::Create {
            title: "Epic".into(),
            is_epic: true,
            ..Default::default()
        })),
    )
    .await?;
    let batch = || {
        vec![
            work::Request {
                item: 1,
                read: Some(work::Read::Plan),
            },
            work::Request {
                item: 2,
                read: None,
            },
        ]
    };
    let mut rows = e.work_get(batch()).await?;
    assert!(matches!(
        rows[1].result,
        Err(work::RowError::ResourceUnavailable)
    ));
    let work::WorkView::Plan(p) = rows.remove(0).result.unwrap() else {
        panic!()
    };
    stale(
        e,
        Command::Work(Task::Execute {
            item: 1,
            expected_version: 2,
            action: work::Execute::Start { reason: None },
        }),
        Target::Task,
        1,
    )
    .await;
    stale(
        e,
        Command::Work(Task::Plan {
            item: 1,
            expected_version: 1,
            action: Plan::Move {
                parent: None,
                placement: Placement::First,
                expected_orders: vec![work::Order {
                    parent: None,
                    version: p.order_version + 1,
                }],
            },
        }),
        Target::Order,
        p.order_version,
    )
    .await;
    stale(
        e,
        Command::Work(Task::Plan {
            item: 1,
            expected_version: 1,
            action: Plan::EpicMove {
                planned_start_date: None,
                placement: Placement::First,
                expected_epic_order_version: p.epic_order_version + 1,
            },
        }),
        Target::EpicOrder,
        p.epic_order_version,
    )
    .await;
    let work::WorkView::Plan(after) = e.work_get(batch()).await?.remove(0).result.unwrap() else {
        panic!()
    };
    assert_eq!(
        (after.version, after.order_version, after.epic_order_version),
        (1, p.order_version, p.epic_order_version)
    );
    Ok(())
}

pub(super) async fn exercise(core: &Core, db: &Database) -> Result<()> {
    let s = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &s, "Errors").await?;
    let e = core.scope(s.clone());
    check(
        &e.mutate("", task("invalid")).await.unwrap_err(),
        "invalid_mutation_id",
        Kind::Invalid,
        None,
    );
    conflicts(&e).await?;
    let before = verify(core, &s).await?;
    let other = Core::open(db.clone(), Members).await?;
    let pg = matches!(db, Database::Postgres(_));
    // A second writer cannot acquire this lock. Release it only after the refusal.
    let (locked, wait) = tokio::sync::oneshot::channel();
    let (release, done) = tokio::sync::oneshot::channel();
    let hold = core.host_transaction(true, async |c| {
        if pg {
            query("LOCK TABLE members IN ACCESS EXCLUSIVE MODE")
                .execute(c)
                .await?;
        }
        locked.send(()).unwrap();
        done.await.unwrap();
        Ok(())
    });
    let contend = async {
        wait.await.unwrap();
        let result = other
            .host_transaction(true, async |c| {
                if pg {
                    query("LOCK TABLE members IN ACCESS EXCLUSIVE MODE NOWAIT")
                        .execute(c)
                        .await?;
                }
                Ok(())
            })
            .await;
        release.send(()).unwrap();
        result.unwrap_err()
    };
    let (held, busy) = tokio::join!(hold, contend);
    held?;
    check(&busy, "storage_busy", Kind::Temporary, None);
    let driver = core
        .host_transaction(false, async |c| {
            query("SELECT private_driver_marker FROM members")
                .execute(c)
                .await?;
            Ok(())
        })
        .await
        .unwrap_err();
    check(&driver, "storage_error", Kind::Storage, None);
    for err in [
        driver,
        Error::from_code("postgres://private_host_marker"),
        Error::host(),
    ] {
        let rendered = format!("{err} {err:?} {:?}", Failure::from(&err));
        assert!(
            !rendered.contains("private_")
                && !rendered.contains("SELECT")
                && !rendered.contains("postgres://")
        );
    }
    assert_eq!(verify(core, &s).await?, before);
    core.administer(&s, async |c| {
        query("UPDATE members SET limited=3 WHERE project=$1")
            .bind(s.project_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    let policy = e.mutate("failed-policy", task("denied")).await.unwrap_err();
    assert!(policy.is_host() && !policy.retryable());
    assert_eq!(
        core.verify_project(Uuid::parse_str(s.project_id())?)
            .await?,
        before
    );
    println!(
        "PASS six version targets, missing edge, reconciliation, replay, partial rows, contention and private SQL"
    );
    Ok(())
}
