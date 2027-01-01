//! Exercise Project reads through the default-free public API.
use super::*;
use fourdt_core::{
    ImportantKnowledge,
    project::{Field, Origin, RestorePlan, Resume},
    work::{Attention, AttentionReason, Status, WorkSummary},
};
use sqlx::Connection;

fn pin(key: &str) -> ImportantKnowledge {
    ImportantKnowledge {
        key: key.into(),
        position: 3,
    }
}

fn edit(version: i64, patch: ProjectPatch) -> Command {
    Command::UpdateProject {
        version,
        reason: "Context".into(),
        patch,
    }
}

fn revise(key: &str) -> Command {
    Command::Knowledge(knowledge::Mutation::Update {
        key: key.into(),
        version: 1,
        reason: "Edit".into(),
        patch: knowledge::Patch {
            body: Some("New text".into()),
            ..Default::default()
        },
    })
}

fn restore(plan: &RestorePlan, confirm: bool) -> Command {
    Command::RestoreProject {
        version: plan.expected_version,
        source: plan.target.version,
        reason: "Restore pins".into(),
        token: plan.token.clone(),
        return_archived: confirm,
    }
}

async fn history(e: &Engine) -> Result<()> {
    let empty = e.project_history(Some(1)).await?;
    assert!(empty.items.is_empty() && empty.next_before.is_none());
    let mut version = e.project().await?.version;
    while version < 24 {
        let id = format!("edit-{version}");
        e.mutate(
            &id,
            edit(
                version,
                ProjectPatch {
                    brief: Some(id.clone()),
                    ..Default::default()
                },
            ),
        )
        .await?;
        version += 1;
    }
    let first = e.project_history(None).await?;
    assert_eq!(first.items.len(), 20);
    assert_eq!(first.next_before, Some(5));
    let last = e.project_history(first.next_before).await?;
    assert_eq!(last.next_before, None);
    assert_eq!(last.items.last().unwrap().origin, Origin::Init);
    assert!(
        first
            .items
            .iter()
            .chain(&last.items)
            .map(|r| r.version)
            .eq((1..=24).rev())
    );
    let exact = e.project_history(Some(21)).await?;
    assert_eq!(exact.items.len(), 20);
    assert_eq!(exact.next_before, None);
    Ok(())
}

async fn access(core: &Core, s: &Scope, e: &Engine) -> Result<()> {
    for level in [1_i64, 2, 0] {
        core.host_transaction(true, async |c| {
            query("UPDATE members SET limited=$1 WHERE project=$2 AND actor=$3")
                .bind(level)
                .bind(s.project_id())
                .bind(s.actor_id())
                .execute(c)
                .await?;
            Ok(())
        })
        .await?;
        match level {
            1 => {
                let context = e.resume().await?;
                assert!(context.project.important_knowledge.is_empty());
                assert_eq!(context.knowledge.len(), 1);
                assert_eq!(context.knowledge[0].key, "other");
                let past = e.project_revision(2).await?;
                assert!(past.project.important_knowledge.is_empty() && past.knowledge.is_empty());
                e.project_read_with(async |_, _, state, grants| {
                    assert!(state.important_knowledge.is_empty());
                    assert!(!grants.can("guide", knowledge::Level::Read));
                    Ok(())
                })
                .await?;
                let denied = e.project_restore_preview(2, 1).await.unwrap_err();
                assert_eq!(Failure::from(&denied).code, "resource_unavailable");
            }
            2 => {
                for err in [
                    e.project_revision(2).await.unwrap_err(),
                    e.project_history(None).await.unwrap_err(),
                ] {
                    assert_eq!(Failure::from(&err).code, "resource_unavailable");
                }
            }
            _ => assert_eq!(e.project_revision(2).await?.knowledge[0].key, "guide"),
        }
    }
    Ok(())
}

async fn recovery(e: &Engine) -> Result<()> {
    // Archive preview belongs to the separate Knowledge API.
    let token = e.archive_preview("guide", 2).await?.token;
    e.mutate(
        "archive",
        Command::Knowledge(knowledge::Mutation::Archive {
            key: "guide".into(),
            version: 2,
            token,
            confirm: Some(true),
        }),
    )
    .await?;
    assert_eq!(
        e.project_revision(3).await?.revision.origin,
        Origin::Archive("archive".into())
    );
    e.mutate(
        "replace",
        edit(
            3,
            ProjectPatch {
                important_knowledge: Some(vec![pin("other")]),
                ..Default::default()
            },
        ),
    )
    .await?;
    let before = e.project_history(None).await?;
    let current = e.resume().await?;
    let archived = e.project_revision(2).await?;
    let plan = e.project_restore_preview(4, 2).await?;
    assert_eq!(plan.expected_version, 4);
    assert_eq!(plan.target, archived.project);
    assert_eq!(plan.changed_fields, [Field::ImportantKnowledge]);
    assert_eq!(plan.archived, ["guide"]);
    assert!(plan.knowledge[0].archived && !plan.token.is_empty());
    assert_eq!(plan.removed_pins[0].key, "other");
    assert_eq!(e.resume().await?, current);
    assert_eq!(e.project_revision(2).await?, archived);
    let declined = e
        .mutate("decline", restore(&plan, false))
        .await
        .unwrap_err();
    assert_eq!(
        Failure::from(&declined).code,
        "archive_confirmation_required"
    );
    assert_eq!(e.resume().await?, current);
    assert_eq!(e.project_revision(2).await?, archived);
    assert_eq!(e.project_history(None).await?, before);
    e.mutate("move-removed", revise("other")).await?;
    let fresh = e.project_restore_preview(4, 2).await?;
    assert_ne!(fresh.token, plan.token);
    assert_eq!(fresh.removed_pins[0].current_version, 2);
    let stale = e.mutate("stale", restore(&plan, true)).await.unwrap_err();
    assert_eq!(Failure::from(&stale).code, "stale_plan");
    assert_eq!(e.project_history(None).await?, before);
    assert_eq!(e.project_restore_preview(4, 2).await?, fresh);
    assert_eq!(e.project_revision(2).await?, archived);
    e.mutate("apply", restore(&fresh, true)).await?;
    let restored = e.project_revision(5).await?;
    assert_eq!(
        restored.revision.origin,
        Origin::Restore {
            client_mutation_id: "apply".into(),
            restored_from: 2
        }
    );
    assert_eq!(restored.project.important_knowledge, [pin("guide")]);
    let binding = &restored.knowledge[0];
    assert!(!binding.archived);
    assert_eq!(
        (
            binding.version,
            binding.text_version,
            binding.current_version
        ),
        (4, 2, 4)
    );
    assert_eq!(e.project_revision(2).await?.knowledge[0].version, 1);
    e.mutate("apply", restore(&fresh, true)).await?;
    assert_eq!(e.project().await?, restored.project);
    Ok(())
}

// Pause the reader after Core has selected its data. Let an independent host
// commit a task and its notification before querying the host table.
async fn snapshots(core: &Core, db: &Database, s: &Scope) -> Result<()> {
    if let Database::Sqlite(path) = db {
        let mut conn = AnyConnection::connect(&format!("sqlite://{}", path.display())).await?;
        let mode: String = query_scalar("PRAGMA journal_mode=WAL")
            .fetch_one(&mut conn)
            .await?;
        assert_eq!(mode, "wal");
    }
    let other = Core::open(db.clone(), Members).await?;
    let e = core.scope(s.clone());
    for (id, expected) in [("project-read", 0), ("resume", 1)] {
        let (ready, start) = tokio::sync::oneshot::channel();
        let (done, committed) = tokio::sync::oneshot::channel();
        let writer = async {
            start.await.unwrap();
            other
                .mutate_with(
                    s,
                    id,
                    task(id),
                    &Log {
                        scope: s,
                        id,
                        fault: Fault::None,
                    },
                )
                .await?;
            done.send(()).unwrap();
            Ok::<_, Error>(())
        };
        let read = async move |c: &mut AnyConnection, name: String| {
            ready.send(()).unwrap();
            committed.await.unwrap();
            let count = query_scalar("SELECT count(*) FROM notifications WHERE project=$1")
                .bind(s.project_id())
                .fetch_one(c)
                .await?;
            Ok(Snapshot(name, count))
        };
        let reader = async {
            if id == "project-read" {
                e.project_read_with(async |c, ctx, state, _| {
                    assert_eq!(ctx.project_id(), s.project_id());
                    read(c, state.name).await
                })
                .await
            } else {
                e.resume_with(async |c, context| {
                    assert_eq!(context.work_summary.planned, expected);
                    read(c, context.project.name).await
                })
                .await
            }
        };
        let (seen, ()) = tokio::try_join!(reader, writer)?;
        assert_eq!(seen, Snapshot("Project".into(), expected));
        assert_eq!(
            snapshot(core, s).await?,
            Snapshot("Project".into(), expected + 1)
        );
        assert_eq!(e.resume().await?.work_summary.planned, expected + 1);
    }
    for err in [
        e.project_read_with::<()>(async |_, _, _, _| Err(Error::host()))
            .await
            .unwrap_err(),
        e.resume_with::<()>(async |_, _| Err(Error::host()))
            .await
            .unwrap_err(),
    ] {
        assert!(err.is_host());
    }
    Ok(())
}

pub(super) async fn exercise(core: &Core, db: &Database, stranger: &Scope) -> Result<()> {
    let denied = core.scope(stranger.clone());
    for err in [
        denied
            .project_read_with::<()>(async |_, _, _, _| panic!("unauthorized read"))
            .await
            .unwrap_err(),
        denied
            .resume_with::<()>(async |_, _| panic!("unauthorized summary"))
            .await
            .unwrap_err(),
    ] {
        assert_eq!(Failure::from(&err).code, "resource_unavailable");
    }
    let s = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &s, "Project").await?;
    let e = core.scope(s.clone());
    let empty: Resume = e.resume().await?;
    assert!(
        empty.work.is_empty()
            && empty.knowledge.is_empty()
            && empty.project.important_knowledge.is_empty()
    );
    assert_eq!(empty.work_summary, WorkSummary::default());
    assert_eq!(empty.project.name, "Project");
    assert_eq!(empty.project.version, 1);
    assert_eq!(empty.project.actor_id, s.actor_id());
    assert_eq!(empty.project.project_id, s.project_id());
    for key in ["guide", "other"] {
        e.mutate(
            key,
            Command::Knowledge(knowledge::Mutation::Create {
                record: knowledge::Record {
                    key: key.into(),
                    title: format!("Title {key}"),
                    ..Default::default()
                },
                parents: vec![],
            }),
        )
        .await?;
    }
    e.mutate(
        "pin",
        edit(
            1,
            ProjectPatch {
                user_instructions: Some("Read first".into()),
                important_knowledge: Some(vec![pin("guide")]),
                ..Default::default()
            },
        ),
    )
    .await?;
    e.mutate("revise", revise("guide")).await?;
    e.mutate(
        "assigned",
        Command::Work(work::Mutation::Create(work::Create {
            assignee_user_id: Some(s.actor_id().into()),
            title: "Question".into(),
            ..Default::default()
        })),
    )
    .await?;
    e.mutate(
        "ask",
        Command::Work(work::Mutation::Blocker {
            item: 1,
            expected_version: 1,
            action: work::Blocker::Create {
                blocker: work::Obstacle::InputRequired {
                    question: "When?".into(),
                },
                previous_blocker_id: None,
            },
        }),
    )
    .await?;
    let context = e.resume().await?;
    let list = e.work_find(Default::default()).await?;
    let row = &list.items[0];
    assert_eq!(row.task.status, Status::Blocked);
    assert_eq!(row.primary_attention, Some(Attention::InputRequired));
    assert_eq!(row.attention, [AttentionReason::InputRequired { count: 1 }]);
    assert_eq!(row.assignee_user_id.as_deref(), Some(s.actor_id()));
    assert_eq!(context.project.user_instructions, "Read first");
    let doc = &context.project.important_knowledge[0];
    assert_eq!(
        (
            doc.key.as_str(),
            doc.position,
            doc.title.as_str(),
            doc.version
        ),
        ("guide", 3, "Title guide", 2)
    );
    assert_eq!(context.knowledge[0].title, doc.title);
    assert_eq!(context.knowledge[0].version, 2);
    let task = &context.work[0];
    assert_eq!(
        (task.item, task.status, task.version),
        (1, Status::Blocked, 2)
    );
    assert_eq!(task.assignee_user_id.as_deref(), Some(s.actor_id()));
    assert_eq!(task.attention, Some(Attention::InputRequired));
    assert_eq!(
        task.attention_reasons,
        [AttentionReason::InputRequired { count: 1 }]
    );
    assert_eq!(context.work_summary.blocked, 1);
    let past = e.project_revision(2).await?;
    assert_eq!(past.project, e.project().await?);
    assert_eq!(past.revision.actor_id, s.actor_id());
    assert!(past.revision.changed_at_ms > 0);
    assert_eq!(past.revision.reason, "Context");
    assert_eq!(past.revision.origin, Origin::Update("pin".into()));
    assert_eq!(
        past.revision.changed_fields,
        [Field::UserInstructions, Field::ImportantKnowledge]
    );
    let bound = &past.knowledge[0];
    assert_eq!(
        (bound.version, bound.text_version, bound.current_version),
        (1, 1, 2)
    );
    assert_eq!(bound.position, 3);
    Uuid::parse_str(&bound.record_id)?;
    access(core, &s, &e).await?;
    recovery(&e).await?;
    history(&e).await?;
    snapshots(core, db, &s).await?;
    println!(
        "PASS typed resume, grants, revision bindings, restore safety, 0/20/24 history and two concurrent host reads"
    );
    Ok(())
}
