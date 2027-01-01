use super::*;
use serde_json::{Value, json};
use sqlx::AnyConnection;
use sqlx::query_scalar;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

#[derive(Clone)]
struct TestHost {
    owner: String,
    member: String,
    member_project: String,
    revoked: Arc<AtomicBool>,
    read_only: Arc<AtomicBool>,
    manage: Arc<AtomicBool>,
    grants: Arc<std::sync::Mutex<knowledge::Access>>,
}
impl Policy for TestHost {
    fn knowledge<'a>(
        &'a self,
        _: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
    ) -> Grants<'a> {
        Box::pin(async move {
            Ok(if scope.actor_id() == self.owner {
                knowledge::Access::All
            } else {
                self.grants.lock().unwrap().clone()
            })
        })
    }
    fn allows<'a>(
        &'a self,
        conn: &'a mut AnyConnection,
        scope: &'a ExecutionContext,
        permission: Permission,
    ) -> Decision<'a> {
        Box::pin(async move {
            // Read on the connection passed by Core so the test also detects a second
            // transaction or a decision cached before the request.
            let n: i64 = query_scalar("SELECT count(*) FROM projects WHERE project_id=$1")
                .bind(scope.project_id())
                .fetch_one(conn)
                .await?;
            Ok(n == 1
                && (scope.actor_id() == self.owner
                    || (scope.actor_id() == self.member
                        && scope.project_id() == self.member_project
                        && !self.revoked.load(Ordering::SeqCst)
                        && (permission != Permission::Write
                            || !self.read_only.load(Ordering::SeqCst))
                        && (permission != Permission::ManageProject
                            || self.manage.load(Ordering::SeqCst)))))
        })
    }
}

fn note(title: &str) -> Command {
    Command::Knowledge(knowledge::Mutation::Create {
        record: knowledge::Record {
            key: "guide".into(),
            title: title.into(),
            body: format!("# {title}"),
            ..Default::default()
        },
        parents: vec![],
    })
}
fn task(title: &str) -> Command {
    Command::Work(work::Mutation::Create(work::Create {
        title: title.into(),
        ..Default::default()
    }))
}
fn update() -> Command {
    Command::UpdateProject {
        version: 2,
        reason: "new instructions".into(),
        patch: ProjectPatch {
            language: Some("ru".into()),
            ..Default::default()
        },
    }
}

#[track_caller]
fn unavailable<T>(result: Result<T>) {
    let Err(err) = result else {
        panic!("restricted operation succeeded");
    };
    let failure = error::Failure::from(&err);
    assert_eq!(failure.code, "resource_unavailable");
    assert_eq!(failure.kind, error::Kind::Access);
    assert!(failure.current_version.is_none() && !failure.retryable);
}

async fn shared_version(owner: &Engine, member: &Engine) -> Result<()> {
    let save = |version, name: &str| Command::UpdateProject {
        version,
        reason: String::new(),
        patch: ProjectPatch {
            name: Some(name.into()),
            require_review_by_default: Some(true),
            ..Default::default()
        },
    };
    let original = owner.project().await?;
    let initial_history = owner.project_history(None).await?;
    unavailable(member.mutate("both", save(1, "New")).await);
    unavailable(member.project_history(None).await);
    unavailable(member.project_revision(1).await);
    unavailable(member.project_restore_preview(1, 1).await);
    assert_eq!(owner.project().await?, original);
    assert_eq!(owner.project_history(None).await?, initial_history);
    let first = owner.mutate("both", save(1, "New")).await?;
    let saved = owner.project().await?;
    assert_eq!(saved.name, "New");
    assert!(saved.require_review_by_default);
    let history = owner.project_history(None).await?;
    assert_eq!(history.items.len(), 2);
    assert_eq!(
        json!(first)["changedFields"],
        json!(["name", "requireReviewByDefault"])
    );
    let e = owner.mutate("stale", save(1, "Old")).await.unwrap_err();
    let conflict = error::Failure::from(&e);
    assert_eq!(conflict.code, "version_conflict");
    assert_eq!(conflict.current_version, Some(2));
    assert!(!first.replayed);
    let mut expected = first;
    expected.replayed = true;
    assert_eq!(owner.mutate("both", save(1, "New")).await?, expected);
    let changed = owner.mutate("both", save(2, "New")).await.unwrap_err();
    assert_eq!(error::Failure::from(&changed).code, "idempotency_conflict");
    assert_eq!(
        json!(owner.mutate("noop", save(2, "New")).await?)["changed"],
        false
    );
    assert_eq!(owner.project().await?, saved);
    assert_eq!(owner.project_history(None).await?, history);
    Ok(())
}

async fn check_task_snapshot(engine: &Engine) -> Result<()> {
    let project = engine.scope.project_id();
    let expected = engine.resume().await?;
    assert_eq!(expected.work[0].title, "First");
    assert_eq!(expected.work[0].version, 1);
    let mut tx = engine.store.begin(false).await?;
    let original: String =
        query_scalar("SELECT snapshot FROM tasks WHERE project_id=$1 AND item=1")
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;

    let replace = async |snapshot: &str| -> Result<()> {
        let mut tx = engine.store.begin(true).await?;
        let result = sqlx::query("UPDATE tasks SET snapshot=$1 WHERE project_id=$2 AND item=1")
            .bind(snapshot)
            .bind(project)
            .execute(&mut *tx)
            .await?;
        assert_eq!(result.rows_affected(), 1);
        tx.commit().await?;
        Ok(())
    };
    let search = || crate::search::Search {
        scope: crate::search::Scope::Work,
        query: "First".into(),
        lifecycle: Default::default(),
        limit: None,
        after: None,
    };
    let hits = engine.search(search()).await?;
    let list = engine.work_find(Default::default()).await?;
    assert_eq!((hits.items.len(), list.items.len()), (1, 1));
    for field in ["version", "title", "attention", "cycleId", "requiresReview"] {
        let mut damaged: Value = serde_json::from_str(&original)?;
        if field == "attention" {
            damaged[field] = json!([{"type":"input_required","count":"one"}]);
        } else {
            assert!(damaged.as_object_mut().unwrap().remove(field).is_some());
        }
        replace(&damaged.to_string()).await?;
        let mut called = false;
        let result = engine
            .resume_with(async |_, _| {
                called = true;
                Ok(())
            })
            .await;
        let bad_hits = engine.search(search()).await;
        let bad_list = engine.work_find(Default::default()).await;
        replace(&original).await?;
        for error in [bad_hits.unwrap_err(), bad_list.unwrap_err()] {
            assert_eq!(
                error::Failure::from(&error).code,
                "invalid_request",
                "{field}"
            );
        }
        assert_eq!(engine.search(search()).await?, hits);
        assert_eq!(engine.work_find(Default::default()).await?, list);
        assert!(!called, "host received a snapshot with invalid {field}");
        assert_eq!(
            error::Failure::from(&result.unwrap_err()).code,
            "invalid_request"
        );
        assert_eq!(engine.resume().await?, expected);
    }
    Ok(())
}

async fn exercise(db: impl Fn() -> Database) -> Result<()> {
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let p = Uuid::new_v4();
    let q = Uuid::new_v4();
    let policy = TestHost {
        owner: owner.to_string(),
        member: member.to_string(),
        member_project: p.to_string(),
        revoked: Arc::new(AtomicBool::new(false)),
        read_only: Arc::new(AtomicBool::new(false)),
        manage: Arc::new(AtomicBool::new(false)),
        grants: Arc::new(std::sync::Mutex::new(knowledge::Access::All)),
    };
    let core = Core::init(db(), policy.clone()).await?;
    let first = ExecutionContext::new(p, owner);
    let second = ExecutionContext::new(q, owner);
    let a = core.scope(first.clone());
    let b = core.scope(second.clone());
    for result in [
        Engine::open(db()).await,
        Engine::init(db(), "Local", "").await,
    ] {
        let Err(err) = result else {
            panic!("a Standalone engine opened an embedded database");
        };
        assert_eq!(error::Failure::from(&err).code, "wrong_host");
    }

    // Fail initial revision validation after inserting the project.
    let mut tx = a.store.begin(true).await?;
    let err = storage::provision(&mut tx, &first, "Partial", "", "123")
        .await
        .unwrap_err();
    assert_eq!(error::Failure::from(&err).code, "invalid_language");
    tx.rollback().await?;
    for sql in [
        "SELECT count(*) FROM projects",
        "SELECT count(*) FROM project_revisions",
        "SELECT count(*) FROM work_state",
    ] {
        let mut tx = a.store.begin(false).await?;
        let n: i64 = query_scalar(sql).fetch_one(&mut *tx).await?;
        assert_eq!(n, 0);
        tx.commit().await?;
    }
    core.provision(&first, "A", "one").await?;
    core.provision(&second, "B", "two").await?;
    let (x, y) = tokio::join!(
        a.mutate("note", note("Alpha")),
        b.mutate("note", note("Beta"))
    );
    assert!(!x?.replayed);
    assert!(!y?.replayed);
    let (x, y) = tokio::join!(
        a.mutate("task", task("First")),
        b.mutate("task", task("Second"))
    );
    assert_eq!(json!(x?)["item"], 1);
    assert_eq!(json!(y?)["item"], 1);
    assert!(a.mutate("task", task("First")).await?.replayed);
    let conflict = a.mutate("task", task("Second")).await.unwrap_err();
    assert_eq!(error::Failure::from(&conflict).code, "idempotency_conflict");
    assert_eq!(a.resume().await?.knowledge[0].title, "Alpha");
    assert_eq!(b.resume().await?.knowledge[0].title, "Beta");
    check_task_snapshot(&a).await?;
    let other = core.scope(ExecutionContext::new(p, member));
    shared_version(&a, &other).await?;
    assert_eq!(json!(other.mutate("task", task("Other")).await?)["item"], 2);
    assert_eq!(
        other.task_batch(&[2], &BTreeMap::from([(2, 1)])).await?[0]["activity"][0]["actorId"],
        member.to_string()
    );
    other
        .mutate(
            "link",
            Command::Work(work::Mutation::Relation(work::Relation::Add {
                from: work::Source::Work { item: 1 },
                to: work::Target::Knowledge {
                    key: "guide".into(),
                },
                kind: work::Kind::References,
            })),
        )
        .await?;
    assert_eq!(
        a.tasks(&[1]).await?[0]["card"]["knowledge"],
        json!(["guide"])
    );
    assert_eq!(b.tasks(&[1]).await?[0]["card"]["knowledge"], json!([]));
    assert_eq!(b.tasks(&[2]).await?[0]["error"], "resource_unavailable");
    unavailable(other.mutate("ctx", update()).await);
    assert_eq!(json!(a.mutate("ctx", update()).await?)["version"], 3);
    assert_eq!(other.project().await?.language, "ru");
    assert_eq!(b.project().await?.language, "en");
    let denied = core.scope(ExecutionContext::new(q, member));
    unavailable(denied.resume().await);
    unavailable(denied.mutate("task", task("Other")).await);
    check_projections(&a, &b, &other, &policy).await?;
    check_grants(&core, &a, &other, &policy).await?;
    policy.revoked.store(true, Ordering::SeqCst);
    unavailable(other.mutate("task", task("Other")).await);
    unavailable(other.mutate("task", task("Different")).await);
    unavailable(other.tasks(&[1]).await);
    unavailable(other.task_batch(&[1], &BTreeMap::from([(1, 1)])).await);
    unavailable(other.knowledge_read(Default::default()).await);
    unavailable(other.project().await);
    unavailable(other.project_history(None).await);
    unavailable(other.resume().await);
    let reopened = Core::open(db(), policy.clone()).await?.scope(first);
    assert_eq!(reopened.project().await?.version, 4);
    assert!(reopened.mutate("ctx", update()).await?.replayed);
    assert_eq!(
        json!(reopened.mutate("new", task("Third")).await?)["item"],
        3
    );
    policy.revoked.store(false, Ordering::SeqCst);
    project_access(&core, &a, &other, &policy).await?;
    check_work_history(&core, &a, &b, &other, &policy, p, q).await
}

async fn check_projections(
    owner: &Engine,
    other: &Engine,
    member: &Engine,
    policy: &TestHost,
) -> Result<()> {
    let card = member.tasks(&[1]).await?[0]["card"].clone();
    assert_eq!(card["actions"]["start"]["allowed"], true);
    let version = card["version"].as_i64().unwrap();
    policy.read_only.store(true, Ordering::SeqCst);
    let denied = member.tasks(&[1]).await?[0]["card"].clone();
    assert!(denied.get("nextStep").is_none());
    assert_eq!(
        denied["actions"]["accept"]["reasons"],
        json!(["permission_denied", "invalid_transition", "invalid_report"])
    );
    let command = Command::Work(work::Mutation::Execute {
        item: 1,
        expected_version: version,
        action: work::Execute::Start { reason: None },
    });
    assert_eq!(
        member
            .mutate("revoked", command)
            .await
            .unwrap_err()
            .to_string(),
        "resource_unavailable"
    );
    policy.read_only.store(false, Ordering::SeqCst);
    assert_eq!(member.tasks(&[1]).await?[0]["card"], card);

    let page = |after| work::Find {
        limit: Some(1),
        after,
        ..Default::default()
    };
    let cursor = member.work_find(page(None)).await?.next_cursor.unwrap();
    for scope in [owner, other] {
        assert_eq!(
            scope
                .work_find(page(Some(cursor.clone())))
                .await
                .unwrap_err()
                .to_string(),
            "invalid_cursor"
        );
    }
    let activity = |after: Option<String>| work::Request {
        item: 1,
        read: Some(work::Read::Activity {
            limit: Some(1),
            cycle_id: None,
            after,
        }),
    };
    let rows = member.work_get(vec![activity(None)]).await?;
    let cursor = json!(rows)[0]["nextCursor"].as_str().unwrap().to_owned();
    *policy.grants.lock().unwrap() = knowledge::Access::Grants(Default::default());
    assert_eq!(
        json!(member.work_get(vec![activity(Some(cursor))]).await?)[0]["error"],
        "invalid_cursor"
    );
    let rows = member
        .projected_work(
            vec![
                work::Request {
                    item: 1,
                    read: None,
                },
                activity(None),
            ],
            vec![
                work::Projection::default(),
                work::Projection {
                    event: Some(1),
                    ..Default::default()
                },
            ],
            async |conn, rows| {
                let version: i64 =
                    query_scalar("SELECT version FROM tasks WHERE project_id=$1 AND item=1")
                        .bind(member.scope.project_id())
                        .fetch_one(conn)
                        .await?;
                let Ok(work::WorkView::Card(c)) = &rows[0].result else {
                    panic!()
                };
                assert_eq!(c.card.version, version);
                let Ok(work::WorkView::Event(event)) = &rows[1].result else {
                    panic!()
                };
                Ok((c.knowledge_count, event.seq))
            },
        )
        .await?;
    assert_eq!(rows.0, Some(0));
    assert_eq!(rows.1, 1);
    if member.store.pg {
        let events = work::Projection {
            events: vec!["created".into()],
            ..Default::default()
        };
        let rows = member
            .projected_work(vec![activity(None)], vec![events], async |_, rows| Ok(rows))
            .await?;
        let Ok(work::WorkView::Activity(page)) = &rows[0].result else {
            panic!()
        };
        assert!(matches!(
            page.items[0].details,
            work::EventDetails::Created { .. }
        ));
        assert!(page.next_cursor.is_none());
    }
    *policy.grants.lock().unwrap() = knowledge::Access::All;
    Ok(())
}

async fn check_work_history(
    core: &Core,
    a: &Engine,
    b: &Engine,
    other: &Engine,
    policy: &TestHost,
    p: Uuid,
    q: Uuid,
) -> Result<()> {
    assert_eq!(core.verify_project(p).await?.next_item, 4);
    assert_eq!(core.verify_project(q).await?.next_item, 2);
    unavailable(core.verify_project(Uuid::new_v4()).await);
    // A same-key document in another project cannot supply a report or its history.
    let current = |item| work::Request {
        item,
        read: Some(work::Read::CurrentReport),
    };
    let report = json!(a.work_get(vec![current(1)]).await?)[0]["report"].clone();
    assert_eq!(
        json!(b.work_get(vec![current(1)]).await?)[0]["error"],
        "resource_unavailable"
    );
    let by_id = work::Request {
        item: 1,
        read: Some(work::Read::Report {
            report_id: report["reportId"].as_str().unwrap().into(),
        }),
    };
    assert_eq!(
        json!(b.work_get(vec![by_id]).await?)[0]["error"],
        "resource_unavailable"
    );
    let guide = async |project: Uuid| -> Result<String> {
        core.host_transaction(false, async |conn| {
            Ok(query_scalar(
                "SELECT record_id FROM knowledge WHERE project_id=$1 AND doc_key='guide'",
            )
            .bind(project.to_string())
            .fetch_one(conn)
            .await?)
        })
        .await
    };
    let record = guide(p).await?;
    assert_ne!(record, guide(q).await?);
    assert_eq!(report["materials"][1]["recordId"], record);
    let saved = core.verify_project(p).await?;
    let submit = || {
        Command::Work(work::Mutation::Execute {
            item: 1,
            expected_version: 2,
            action: work::Execute::Submit {
                report: work::Submission::Existing {
                    report_id: report["reportId"].as_str().unwrap().into(),
                },
            },
        })
    };
    assert_eq!(
        other
            .mutate("send", submit())
            .await
            .unwrap_err()
            .to_string(),
        "resource_unavailable"
    );
    *policy.grants.lock().unwrap() = knowledge::Access::All;
    assert_eq!(
        json!(other.mutate("send", submit()).await?)["status"],
        "review"
    );
    assert!(other.mutate("send", submit()).await?.replayed);
    *policy.grants.lock().unwrap() = knowledge::Access::Grants(Default::default());
    assert_eq!(
        other
            .mutate("send", submit())
            .await
            .unwrap_err()
            .to_string(),
        "resource_unavailable"
    );
    assert_eq!(core.verify_project(p).await?.activity, saved.activity + 1);

    // Denial also applies to a decision on an otherwise current report.
    let accept = Command::Work(work::Mutation::Execute {
        item: 1,
        expected_version: 3,
        action: work::Execute::Accept {
            report_id: report["reportId"].as_str().unwrap().into(),
            comment: None,
        },
    });
    assert_eq!(
        other
            .mutate("decide", accept)
            .await
            .unwrap_err()
            .to_string(),
        "resource_unavailable"
    );
    assert_eq!(a.tasks(&[1]).await?[0]["card"]["status"], "review");

    // Keep item 1 in p intact while damaging the same number in q.
    b.mutate(
        "comment",
        Command::Work(work::Mutation::Activity {
            item: 1,
            action: work::Activity::Comment {
                body: "sentinel".into(),
                materials: vec![],
            },
        }),
    )
    .await?;
    let question = Command::Work(work::Mutation::Blocker {
        item: 1,
        expected_version: 1,
        action: work::Blocker::Create {
            blocker: work::Obstacle::InputRequired {
                question: "Ready?".into(),
            },
            previous_blocker_id: None,
        },
    });
    let id = json!(b.mutate("question", question).await?)["blockerId"]
        .as_str()
        .unwrap()
        .to_owned();
    b.mutate(
        "reply",
        Command::Work(work::Mutation::Blocker {
            item: 1,
            expected_version: 2,
            action: work::Blocker::Answer {
                blocker_id: id,
                body: "Waiting".into(),
                resolve: false,
            },
        }),
    )
    .await?;
    core.verify_project(q).await?;

    // Break just q. Both hosts must reject missing history and retired numbers.
    for (sql, reason) in [
        (
            "UPDATE work_state SET next_item=6 WHERE project_id=$1",
            "invalid_numbering",
        ),
        (
            "UPDATE work_state SET next_item=2 WHERE project_id=$1",
            "ok",
        ),
        (
            "UPDATE activity SET event=replace(event,'sentinel','   ') WHERE project_id=$1 AND seq=2",
            "invalid_comment",
        ),
        (
            "UPDATE activity SET event=replace(event,'   ','sentinel') WHERE project_id=$1 AND seq=2",
            "ok",
        ),
        (
            "DELETE FROM work_answers WHERE project_id=$1",
            "missing_answer",
        ),
        (
            "DELETE FROM work_blockers WHERE project_id=$1",
            "missing_blocker",
        ),
        (
            "DELETE FROM activity WHERE project_id=$1",
            "incomplete_task_history",
        ),
    ] {
        core.host_transaction(true, async |conn| {
            sqlx::query(sql).bind(q.to_string()).execute(conn).await?;
            Ok(())
        })
        .await?;
        let result = core.verify_project(q).await;
        if reason == "ok" {
            result?;
        } else {
            assert_eq!(result.unwrap_err().to_string(), reason);
            if matches!(reason, "invalid_numbering" | "incomplete_task_history") {
                let change = if reason == "invalid_numbering" {
                    task("No gap")
                } else {
                    Command::Work(work::Mutation::Activity {
                        item: 1,
                        action: work::Activity::Comment {
                            body: "No reuse".into(),
                            materials: vec![],
                        },
                    })
                };
                assert_eq!(
                    b.mutate("guard", change).await.unwrap_err().to_string(),
                    reason
                );
            }
        }
        core.verify_project(p).await?;
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn sqlite_follows_physical_parent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("nested/subdir"))?;
    std::os::unix::fs::symlink("nested/subdir", root.join("shortcut"))?;
    let db = Database::Sqlite(root.join("shortcut/../team.sqlite"));
    let project = Engine::init(db.clone(), "Test", "")
        .await?
        .resume()
        .await?
        .project;
    assert!(!root.join("team.sqlite").exists());
    let target = Database::Sqlite(root.join("nested/team.sqlite"));
    for source in [db, target] {
        assert_eq!(
            Engine::open(source)
                .await?
                .resume()
                .await?
                .project
                .project_id,
            project.project_id
        );
    }
    dir.close()?;
    Ok(())
}

#[tokio::test]
async fn embedded_sqlite() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.sqlite");
    let result = exercise(|| Database::Sqlite(path.clone())).await;
    dir.close()?;
    result
}

#[tokio::test]
#[ignore = "run via tests/foundation.py --both on a private disposable PostgreSQL cluster"]
async fn embedded_postgres() -> Result<()> {
    let url = std::env::var("FOURDT_TEST_URL").expect("disposable database");
    ensure!(
        url.contains("/core_test?host=%2F"),
        "expected a disposable test cluster"
    );
    exercise(|| Database::Postgres(url.clone())).await
}

// Compare every visible event and the end of the cursor chain, including
// the page after a hidden link. A physical OFFSET can repeat a visible row.
async fn history_pages(reader: &Engine, expected: &[&Value]) -> Result<()> {
    let mut after = None;
    for (i, event) in expected.iter().enumerate() {
        let page = reader
            .knowledge_history("shared", Some(1), after.as_deref())
            .await?;
        assert_eq!(json!(page.items), json!([event]));
        after = page.next_cursor;
        assert_eq!(after.is_some(), i + 1 < expected.len());
    }
    Ok(())
}

async fn check_grants(
    core: &Core,
    owner: &Engine,
    member: &Engine,
    policy: &TestHost,
) -> Result<()> {
    use knowledge::{Access, Level, Mutation, Record};
    let create = |key: &str, parents: Vec<String>| {
        Command::Knowledge(Mutation::Create {
            record: Record {
                key: key.to_owned(),
                title: key.to_owned(),
                body: "own text".into(),
                ..Default::default()
            },
            parents,
        })
    };
    owner.mutate("branch", create("branch", vec![])).await?;
    owner
        .mutate(
            "shared",
            create("shared", vec!["guide".into(), "branch".into()]),
        )
        .await?;
    owner
        .mutate(
            "pin",
            Command::UpdateProject {
                version: 3,
                reason: "pin".into(),
                patch: ProjectPatch {
                    important_knowledge: Some(vec![ImportantKnowledge {
                        key: "guide".into(),
                        position: 0,
                    }]),
                    ..Default::default()
                },
            },
        )
        .await?;
    let set = |pairs: &[(&str, Level)]| {
        *policy.grants.lock().unwrap() =
            Access::Grants(pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    };
    let edit = || {
        Command::Knowledge(Mutation::Update {
            key: "shared".into(),
            version: 1,
            patch: knowledge::Patch {
                title: Some("Edited".into()),
                ..Default::default()
            },
            reason: String::new(),
        })
    };
    set(&[("branch", Level::Write), ("guide", Level::Read)]);
    assert_eq!(json!(member.mutate("edit", edit()).await?)["version"], 2);
    let history = json!(owner.knowledge_history("shared", None, None).await?);
    let [edit_event, branch, guide, created] = history["items"].as_array().unwrap().as_slice()
    else {
        panic!("expected creation, two links and an edit");
    };
    assert_eq!(branch["details"]["parentKey"], "branch");
    assert_eq!(guide["details"]["parentKey"], "guide");
    history_pages(owner, &[edit_event, branch, guide, created]).await?;
    set(&[("guide", Level::Read)]);
    history_pages(member, &[edit_event, guide, created]).await?;
    set(&[("branch", Level::Write), ("guide", Level::Read)]);
    let material = || {
        Command::Work(work::Mutation::Execute {
            item: 1,
            expected_version: 1,
            action: work::Execute::Report {
                report: work::Report {
                    result: "OK".into(),
                    verification: "checked".into(),
                    materials: vec![
                        work::Material::Knowledge {
                            key: "branch".into(),
                            label: Some("open".into()),
                        },
                        work::Material::Knowledge {
                            key: "guide".into(),
                            label: Some("private label".into()),
                        },
                    ],
                },
            },
        })
    };
    let p = Uuid::parse_str(owner.scope.project_id())?;
    let before = core.verify_project(p).await?;
    for command in [task("Aborted"), material()] {
        assert!(
            core.mutate_with(&member.scope, "abort", command, &FailRecord::Work)
                .await
                .unwrap_err()
                .is_host()
        );
        assert_eq!(core.verify_project(p).await?, before);
        assert_eq!(member.tasks(&[1]).await?[0]["card"]["version"], 1);
    }
    let saved = member.mutate("material", material()).await?;
    let rid = json!(saved)["result"]["reportId"].clone();
    let original = member
        .work_get(vec![work::Request {
            item: 1,
            read: Some(work::Read::CurrentReport),
        }])
        .await?;
    let hidden = json!(original)[0]["report"]["materials"][1].clone();
    assert_eq!(hidden["key"], "guide");
    assert_eq!(hidden["textVersion"], 1);
    member
        .mutate(
            "comment",
            Command::Work(work::Mutation::Activity {
                item: 1,
                action: work::Activity::Comment {
                    body: "check".into(),
                    materials: vec![work::Material::Knowledge {
                        key: "guide".into(),
                        label: Some("private label".into()),
                    }],
                },
            }),
        )
        .await?;
    set(&[("branch", Level::Read)]);
    unavailable(member.mutate("material", material()).await);
    let rows = member
        .work_get(serde_json::from_value(json!([
            {"item":1,"read":{"type":"current_report"}},
            {"item":1,"read":{"type":"activity"}},
            {"item":1,"read":{"type":"references"}},
            {"item":1,"read":{"type":"card","recentActivity":2}},
            {"item":1,"read":{"type":"reports"}},{"item":1,"read":{"type":"report","reportId":rid}}
        ]))?)
        .await?;
    let Ok(work::WorkView::Activity(page)) = &rows[1].result else {
        panic!()
    };
    assert!(
        matches!(&page.items[0].details,work::EventDetails::Comment{materials,..} if matches!(materials.as_slice(),[work::ActivityMaterial::Unavailable]))
    );
    let rows: Vec<_> = rows.into_iter().map(|r| json!(r)).collect();
    let data = json!(rows).to_string();
    assert!(!data.contains("guide") && !data.contains("private label"));
    assert!(!data.contains(hidden["recordId"].as_str().unwrap()) && !data.contains("Alpha"));
    assert_eq!(rows.len(), 6);
    for index in [0, 5] {
        let pins = &rows[index]["report"]["materials"];
        assert_eq!(pins[0]["key"], "branch");
        assert_eq!(pins[1], json!({"type":"unavailable"}));
    }
    for index in [0, 1, 3] {
        assert!(rows[index].to_string().contains("unavailable"));
    }
    assert_eq!(rows[2]["references"], json!([]));
    unavailable(member.mutate("edit", edit()).await);
    let read = || {
        serde_json::from_value::<knowledge::ReadRequest>(
            json!({"records":[{"key":"shared"},{"key":"guide"}]}),
        )
        .unwrap()
    };
    let docs = json!(member.knowledge_read(read()).await?);
    assert_eq!(docs["records"][0]["parents"], json!(["branch"]));
    assert_eq!(docs["records"][1]["error"], "resource_unavailable");
    assert!(
        !json!(member.knowledge_history("shared", None, None).await?)
            .to_string()
            .contains("guide")
    );
    assert_eq!(
        json!(member.project().await?.important_knowledge),
        json!([])
    );
    assert!(!json!(member.resume().await?).to_string().contains("guide"));
    assert_eq!(member.tasks(&[1]).await?[0]["card"]["knowledge"], json!([]));
    unavailable(member.knowledge_revision("guide", 1).await);
    let Err(export) = member.export(None, true).await else {
        panic!("restricted member exported the whole project");
    };
    assert_eq!(error::Failure::from(&export).code, "permission_denied");
    let search = serde_json::from_value(json!({"scope":"knowledge","query":"alpha"}))?;
    assert!(member.search(search).await?.items.is_empty());
    set(&[("shared", Level::Read)]);
    let roots = json!(member.knowledge_read(Default::default()).await?);
    assert_eq!(roots["total"], 1);
    assert_eq!(roots["records"][0]["key"], "shared");
    set(&[("guide", Level::Read), ("branch", Level::Read)]);
    owner
        .mutate(
            "unlink",
            Command::Knowledge(Mutation::Link {
                key: "shared".into(),
                parent: "branch".into(),
                add: false,
                version: 1,
            }),
        )
        .await?;
    assert_eq!(
        json!(member.knowledge_read(read()).await?)["records"][0]["version"],
        2
    );
    set(&[("branch", Level::Read)]);
    assert_eq!(
        json!(member.knowledge_read(read()).await?)["records"][0]["error"],
        "resource_unavailable"
    );
    Ok(())
}
impl Engine {
    async fn tasks(&self, ids: &[i64]) -> Result<Vec<Value>> {
        self.task_batch(ids, &BTreeMap::new()).await
    }
    async fn task_batch(&self, ids: &[i64], recent: &BTreeMap<i64, usize>) -> Result<Vec<Value>> {
        self.work_get(
            ids.iter()
                .map(|&item| work::Request {
                    item,
                    read: Some(work::Read::Card {
                        recent_activity: recent.get(&item).copied(),
                    }),
                })
                .collect(),
        )
        .await
        .map(|rows| rows.into_iter().map(|r| json!(r)).collect())
    }
}

// Exercise a host failure after graph, document and Project writes, before commit.
enum FailRecord {
    Project,
    Work,
}
impl Journal for FailRecord {
    async fn replay(&self, _: &mut AnyConnection) -> Result<Option<Receipt>> {
        Ok(None)
    }
    async fn effects(&self, _: &mut AnyConnection, e: &Effects) -> Result<()> {
        match self {
            Self::Project => assert!(!e.archived.is_empty() || !e.reactivated.is_empty()),
            Self::Work => assert!(e.archived.is_empty() && e.reactivated.is_empty()),
        }
        Ok(())
    }
    async fn record(&self, _: &mut AnyConnection, _: &Receipt) -> Result<()> {
        Err(Error::host())
    }
}

async fn project_access(
    core: &Core,
    owner: &Engine,
    member: &Engine,
    policy: &TestHost,
) -> Result<()> {
    use knowledge::{Access, Level, Mutation};
    let grant = |pairs: &[(&str, Level)]| {
        *policy.grants.lock().unwrap() =
            Access::Grants(pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    };
    grant(&[("guide", Level::Manage)]);
    unavailable(member.archive_preview("guide", 1).await);
    policy.manage.store(true, Ordering::SeqCst);
    grant(&[]);
    let hidden = member.project_revision(4).await?;
    assert!(hidden.knowledge.is_empty());
    assert!(!json!(hidden).to_string().contains("guide"));
    unavailable(member.project_restore_preview(4, 1).await);
    let update = |refs| Command::UpdateProject {
        version: 4,
        reason: String::new(),
        patch: ProjectPatch {
            name: Some("Filtered".into()),
            important_knowledge: refs,
            ..Default::default()
        },
    };
    unavailable(member.mutate("filtered", update(Some(vec![]))).await);
    assert_eq!(
        json!(member.mutate("filtered", update(None)).await?)["version"],
        5
    );
    assert_eq!(owner.project().await?.important_knowledge[0].key, "guide");
    grant(&[("guide", Level::Manage)]);
    let plan = member.archive_preview("guide", 1).await?;
    assert_eq!(plan.removed_pins, ["guide"]);
    assert_eq!(plan.records["shared"], 2);
    let archive = || {
        Command::Knowledge(Mutation::Archive {
            key: "guide".into(),
            version: 1,
            token: plan.token.clone(),
            confirm: Some(true),
        })
    };
    policy.manage.store(false, Ordering::SeqCst);
    unavailable(member.mutate("cut", archive()).await);
    policy.manage.store(true, Ordering::SeqCst);
    assert!(
        core.mutate_with(&member.scope, "cut", archive(), &FailRecord::Project)
            .await
            .unwrap_err()
            .is_host()
    );
    assert_eq!(owner.project().await?.version, 5);
    assert_eq!(member.archive_preview("guide", 1).await?, plan);
    member.mutate("cut", archive()).await?;
    // Losing inherited access to a descendant also prevents replay of the cascade.
    unavailable(member.mutate("cut", archive()).await);
    grant(&[("guide", Level::Manage), ("shared", Level::Manage)]);
    assert!(member.mutate("cut", archive()).await?.replayed);
    policy.manage.store(false, Ordering::SeqCst);
    unavailable(member.mutate("cut", archive()).await);
    policy.manage.store(true, Ordering::SeqCst);
    let plan = member.project_restore_preview(6, 5).await?;
    let restore = || Command::RestoreProject {
        version: 6,
        source: 5,
        token: plan.token.clone(),
        return_archived: true,
        reason: String::new(),
    };
    grant(&[("guide", Level::Read)]);
    unavailable(member.project_restore_preview(6, 5).await);
    unavailable(member.mutate("restore", restore()).await);
    grant(&[("guide", Level::Manage)]);
    assert!(
        core.mutate_with(&member.scope, "restore", restore(), &FailRecord::Project)
            .await
            .unwrap_err()
            .is_host()
    );
    assert_eq!(member.project_restore_preview(6, 5).await?, plan);
    assert_eq!(
        json!(member.mutate("restore", restore()).await?)["version"],
        7
    );
    assert!(member.mutate("restore", restore()).await?.replayed);
    grant(&[]);
    unavailable(member.mutate("restore", restore()).await);
    unavailable(member.knowledge_revision("guide", 1).await);
    unavailable(member.project_restore_preview(7, 5).await);
    assert_eq!(
        owner.project_revision(7).await?.knowledge[0].text_version,
        1
    );
    assert_eq!(owner.project_history(None).await?.items.len(), 7);
    Ok(())
}
