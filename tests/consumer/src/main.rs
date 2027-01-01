//! This program uses only the public crate and tables owned by this host.
use fourdt_core::{
    Command, Core, Database, Decision, Effects, Engine, ExecutionContext as Scope, Grants, Journal,
    MutationOutcome, MutationResult, Permission, Policy, ProjectPatch, Receipt, WorkChange,
    error::Failure,
    knowledge::{self, Access},
    work,
};
use fourdt_core::{Error, Result};
use serde_json::Value;
use sqlx::{AnyConnection, query, query_scalar};
use uuid::Uuid;

mod errors;
mod mutations;
mod notes;
mod project;
mod receipts;
mod search;
mod tasks;
use fourdt_core::search::SearchHit;

struct Members;
impl Policy for Members {
    fn knowledge<'a>(&'a self, c: &'a mut AnyConnection, s: &'a Scope) -> Grants<'a> {
        Box::pin(async move {
            let limited: i64 =
                query_scalar("SELECT limited FROM members WHERE project=$1 AND actor=$2")
                    .bind(s.project_id())
                    .bind(s.actor_id())
                    .fetch_one(c)
                    .await?;
            Ok(if limited == 0 {
                Access::All
            } else {
                Access::Grants([("other".into(), knowledge::Level::Read)].into())
            })
        })
    }
    fn allows<'a>(
        &'a self,
        c: &'a mut AnyConnection,
        s: &'a Scope,
        permission: Permission,
    ) -> Decision<'a> {
        Box::pin(async move {
            let limited: Option<i64> =
                query_scalar("SELECT limited FROM members WHERE project=$1 AND actor=$2")
                    .bind(s.project_id())
                    .bind(s.actor_id())
                    .fetch_optional(c)
                    .await?;
            if limited == Some(3) {
                return Err(Error::host());
            }
            Ok(limited.is_some_and(|level| level < 2 || permission == Permission::Read))
        })
    }
}
enum Fault {
    None,
    Effects,
    Record,
}
struct Log<'a> {
    scope: &'a Scope,
    id: &'a str,
    fault: Fault,
}
impl Journal for Log<'_> {
    async fn replay(&self, c: &mut AnyConnection) -> Result<Option<Receipt>> {
        let data: Option<String> =
            query_scalar("SELECT data FROM journal WHERE project=$1 AND actor=$2 AND id=$3")
                .bind(self.scope.project_id())
                .bind(self.scope.actor_id())
                .bind(self.id)
                .fetch_optional(c)
                .await?;
        Ok(data.map(|s| serde_json::from_str(&s)).transpose()?)
    }
    async fn effects(&self, c: &mut AnyConnection, e: &Effects) -> Result<()> {
        if let Some((n, _)) = e.created_task {
            query("INSERT INTO notifications VALUES ($1,$2)")
                .bind(self.scope.project_id())
                .bind(n)
                .execute(c)
                .await?;
        }
        if matches!(self.fault, Fault::Effects) {
            return Err(sqlx::Error::PoolTimedOut.into());
        }
        Ok(())
    }
    async fn record(&self, c: &mut AnyConnection, r: &Receipt) -> Result<()> {
        query("INSERT INTO journal VALUES ($1,$2,$3,$4)")
            .bind(self.scope.project_id())
            .bind(self.scope.actor_id())
            .bind(self.id)
            .bind(serde_json::to_string(r)?)
            .execute(c)
            .await?;
        if matches!(self.fault, Fault::Record) {
            return Err(Error::host());
        }
        Ok(())
    }
}
fn task(title: &str) -> Command {
    Command::Work(work::Mutation::Create(work::Create {
        title: title.into(),
        ..Default::default()
    }))
}
async fn write(core: &Core, scope: &Scope, title: &str, fail: bool) -> Result<MutationResult> {
    let log = Log {
        scope,
        id: "same",
        fault: if fail { Fault::Record } else { Fault::None },
    };
    core.mutate_with(scope, log.id, task(title), &log).await
}
#[derive(Debug, PartialEq, Eq)]
struct Snapshot(String, i64);
async fn snapshot(core: &Core, s: &Scope) -> Result<Snapshot> {
    core.scope(s.clone())
        .project_read_with(async |c, ctx, project, _| {
            let count: i64 = query_scalar("SELECT count(*) FROM notifications WHERE project=$1")
                .bind(ctx.project_id())
                .fetch_one(c)
                .await?;
            Ok(Snapshot(project.name, count))
        })
        .await
}
async fn provision(core: &Core, s: &Scope, name: &str) -> Result<()> {
    core.provision_with(
        s,
        name,
        "",
        async |_| Ok(None),
        async |c| {
            query("INSERT INTO members(project, actor) VALUES ($1,$2)")
                .bind(s.project_id())
                .bind(s.actor_id())
                .execute(c)
                .await?;
            Ok(())
        },
    )
    .await
}
async fn verify(core: &Core, s: &Scope) -> Result<fourdt_core::ProjectReport> {
    // This example grants administration to every member. The host must
    // authorize this privileged operation before passing a UUID to Core.
    core.administer(s, async |_| Ok(())).await?;
    core.verify_project(Uuid::parse_str(s.project_id())?).await
}
async fn hosted(db: Database) -> Result<()> {
    let core = Core::init(db.clone(), Members).await?;
    if matches!(db, Database::Sqlite(_)) {
        let version: String = core
            .host_transaction(false, async |c| {
                Ok(query_scalar("SELECT sqlite_version()").fetch_one(c).await?)
            })
            .await?;
        println!("Core SQLite {version}");
        let parts = version
            .split('.')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .expect("SQLite version");
        assert!(
            parts.as_slice() >= &[3, 54, 1],
            "expected SQLite 3.54.1 or newer, got {version}"
        );
    }
    core.host_transaction(true,async |c|{
        for sql in ["CREATE TABLE members(project TEXT,actor TEXT,limited BIGINT DEFAULT 0,PRIMARY KEY(project,actor))",
                    "CREATE TABLE journal(project TEXT,actor TEXT,id TEXT,data TEXT,PRIMARY KEY(project,actor,id))",
                    "CREATE TABLE notifications(project TEXT,item BIGINT)"]{query(sql).execute(&mut *c).await?;}
        Ok(())
    }).await?;
    let owner = Uuid::new_v4();
    let a = Scope::new(Uuid::new_v4(), owner);
    let b = Scope::new(Uuid::new_v4(), owner);
    let stranger = Scope::new(Uuid::parse_str(a.project_id())?, Uuid::new_v4());
    provision(&core, &a, "A").await?;
    provision(&core, &b, "B").await?;
    for error in [
        verify(&core, &stranger).await.unwrap_err(),
        snapshot(&core, &stranger).await.unwrap_err(),
        write(&core, &stranger, "forbidden", false)
            .await
            .unwrap_err(),
    ] {
        let denied = Failure::from(&error);
        assert_eq!(denied.code, "resource_unavailable");
        assert!(denied.current_version.is_none());
    }
    assert_eq!(snapshot(&core, &a).await?, Snapshot("A".into(), 0));
    assert_eq!(verify(&core, &a).await?.next_item, 1);
    let failed = write(&core, &a, "wrong", true).await.unwrap_err();
    assert!(failed.is_host());
    assert_eq!(Failure::from(&failed).code, "invalid_request");
    assert_eq!(snapshot(&core, &a).await?, Snapshot("A".into(), 0));
    assert_eq!(verify(&core, &a).await?.next_item, 1);
    let empty_b = verify(&core, &b).await?;
    for (scope, title) in [(&a, "first"), (&b, "second")] {
        if scope.project_id() == b.project_id() {
            assert_eq!(verify(&core, &b).await?, empty_b);
        }
        let answer = write(&core, scope, title, false).await?;
        assert!(!answer.replayed);
        assert!(
            matches!(answer.outcome,MutationOutcome::Work(WorkChange::Create{task,..}) if task.item==1)
        );
        let tasks = core
            .scope(scope.clone())
            .work_get(vec![work::Request {
                item: 1,
                read: None,
            }])
            .await?;
        let Ok(work::WorkView::Card(view)) = &tasks[0].result else {
            panic!()
        };
        assert_eq!(view.card.title, title);
        assert_eq!(verify(&core, scope).await?.next_item, 2);
    }
    let first = verify(&core, &a).await?;
    assert_eq!(first.project_id, Uuid::parse_str(a.project_id())?);
    mutations::atomic(&core, &db).await?;
    mutations::exercise(&core).await?;
    receipts::exercise(&core).await?;
    tasks::exercise(&core, matches!(db, Database::Postgres(_))).await?;
    search::exercise(&core).await?;
    assert_eq!(first, verify(&core, &a).await?);
    let search = |scope, query: &str| fourdt_core::search::Search {
        scope,
        query: query.into(),
        lifecycle: fourdt_core::search::Lifecycle::All,
        limit: Some(10),
        after: None,
    };
    for (s, title, foreign) in [(&a, "first", "second"), (&b, "second", "first")] {
        let engine = core.scope(s.clone());
        for (query, count) in [(title, 1), (foreign, 0), ("wrong", 0)] {
            let hits = engine
                .search(search(fourdt_core::search::Scope::Work, query))
                .await?;
            assert_eq!(hits.items.len(), count);
            if count == 1 {
                let SearchHit::Work(task) = &hits.items[0] else {
                    panic!("expected task")
                };
                assert_eq!(task.item, 1);
                assert_eq!(task.title, title);
                assert_eq!(task.status, work::Status::Planned);
                assert!(!task.approximate && !task.archived);
            }
        }
        let create = Command::Knowledge(knowledge::Mutation::Create {
            record: knowledge::Record {
                key: "same".into(),
                title: title.into(),
                ..Default::default()
            },
            parents: vec![],
        });
        let log = Log {
            scope: s,
            id: "note",
            fault: Fault::None,
        };
        core.mutate_with(s, log.id, create, &log).await?;
        let hits = engine
            .search(search(fourdt_core::search::Scope::Knowledge, title))
            .await?;
        assert_eq!(hits.items.len(), 1);
        let SearchHit::Knowledge(doc) = &hits.items[0] else {
            panic!("expected document")
        };
        assert_eq!(doc.key, "same");
        assert_eq!(doc.title, title);
        assert!(doc.fragment.is_none() && !doc.approximate && !doc.archived);
        assert_eq!(
            engine
                .search(search(fourdt_core::search::Scope::Knowledge, foreign))
                .await?
                .items,
            vec![]
        );
    }
    let denied = core
        .scope(stranger.clone())
        .search(search(fourdt_core::search::Scope::Work, "first"))
        .await
        .unwrap_err();
    assert_eq!(Failure::from(&denied).code, "resource_unavailable");
    errors::exercise(&core, &db).await?;
    notes::exercise(&core).await?;
    project::exercise(&core, &db, &stranger).await?;
    let core = Core::open(db, Members).await?;
    assert!(write(&core, &a, "first", false).await?.replayed);
    assert_eq!(snapshot(&core, &a).await?, Snapshot("A".into(), 1));
    assert_eq!(
        Failure::from(&write(&core, &a, "second", false).await.unwrap_err()).code,
        "idempotency_conflict"
    );
    core.administer(&a, async |c| {
        query("DELETE FROM members WHERE project=$1")
            .bind(a.project_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    let denied = Failure::from(&write(&core, &a, "first", false).await.unwrap_err());
    assert_eq!(denied.code, "resource_unavailable");
    assert!(denied.current_version.is_none());
    let hidden = snapshot(&core, &a).await.unwrap_err();
    assert_eq!(Failure::from(&hidden).code, "resource_unavailable");
    assert_eq!(snapshot(&core, &b).await?, Snapshot("B".into(), 1));
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let result = run(temp.path()).await;
    temp.close()?;
    result
}

async fn run(root: &std::path::Path) -> Result<()> {
    let db = Database::Sqlite(root.join("local.sqlite"));
    let e = Engine::init(db.clone(), "Local", "").await?;
    e.mutate(
        "project",
        Command::UpdateProject {
            version: 1,
            reason: "".into(),
            patch: ProjectPatch {
                brief: Some("updated".into()),
                ..Default::default()
            },
        },
    )
    .await?;
    e.mutate(
        "doc",
        Command::Knowledge(knowledge::Mutation::Create {
            record: knowledge::Record {
                key: "guide".into(),
                title: "Guide".into(),
                ..Default::default()
            },
            parents: vec![],
        }),
    )
    .await?;
    e.mutate("task", task("Local work")).await?;
    let resumed = e.resume().await?;
    assert_eq!(resumed.work[0].title, "Local work");
    assert_eq!(resumed.knowledge[0].key, "guide");
    assert_eq!(e.project_revision(2).await?.project.brief, "updated");
    let e = Engine::open(db).await?;
    let project = e.project().await?;
    assert_eq!(project.version, 2);
    assert_eq!(project.brief, "updated");
    let knowledge::ReadResult::Root(roots) = e.knowledge_read(Default::default()).await? else {
        panic!("expected roots")
    };
    assert_eq!(roots.records[0].key, "guide");
    assert_eq!(
        e.work_find(Default::default()).await?.items[0].task.title,
        "Local work"
    );
    hosted(Database::Sqlite(root.join("embedded.sqlite"))).await?;
    println!("PASS local owner and SQLite host, two projects, policy, journal rollback and replay");
    if let Ok(url) = std::env::var("FOURDT_TEST_URL") {
        hosted(Database::Postgres(url)).await?;
        println!("PASS PostgreSQL host, two projects, policy, journal rollback and replay");
    }
    Ok(())
}
