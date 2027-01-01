//! A trusted SQLite host. Only registered project writers may read and edit.
use fourdt_core::{
    Command, Core, Database, Decision, Effects, Error, ExecutionContext as Scope, Grants, Journal,
    Permission, Policy, Receipt, Result, knowledge::Access, work,
};
use sqlx::{AnyConnection, query, query_scalar};
use uuid::Uuid;

struct Writers;
impl Policy for Writers {
    fn allows<'a>(&'a self, c: &'a mut AnyConnection, s: &'a Scope, p: Permission) -> Decision<'a> {
        Box::pin(async move {
            let count: i64 =
                query_scalar("SELECT count(*) FROM writers WHERE project=$1 AND actor=$2")
                    .bind(s.project_id())
                    .bind(s.actor_id())
                    .fetch_one(c)
                    .await?;
            Ok(count == 1 && matches!(p, Permission::Read | Permission::Write))
        })
    }
    fn knowledge<'a>(&'a self, _: &'a mut AnyConnection, _: &'a Scope) -> Grants<'a> {
        Box::pin(async { Ok(Access::Grants(Default::default())) })
    }
}

struct Log<'a> {
    scope: &'a Scope,
    id: &'a str,
    simulate_failure: bool,
}

impl Journal for Log<'_> {
    async fn replay(&self, c: &mut AnyConnection) -> Result<Option<Receipt>> {
        let stored: Option<String> =
            query_scalar("SELECT data FROM journal WHERE project=$1 AND actor=$2 AND id=$3")
                .bind(self.scope.project_id())
                .bind(self.scope.actor_id())
                .bind(self.id)
                .fetch_optional(c)
                .await?;
        Ok(stored.map(|data| serde_json::from_str(&data)).transpose()?)
    }

    async fn effects(&self, c: &mut AnyConnection, effects: &Effects) -> Result<()> {
        if let Some((item, _)) = effects.created_task {
            query("INSERT INTO outbox VALUES ($1,$2)")
                .bind(self.scope.project_id())
                .bind(item)
                .execute(c)
                .await?;
        }
        Ok(())
    }

    async fn record(&self, c: &mut AnyConnection, receipt: &Receipt) -> Result<()> {
        query("INSERT INTO journal VALUES ($1,$2,$3,$4)")
            .bind(self.scope.project_id())
            .bind(self.scope.actor_id())
            .bind(self.id)
            .bind(serde_json::to_string(receipt)?)
            .execute(c)
            .await?;
        if self.simulate_failure {
            return Err(Error::host());
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
struct Dashboard {
    project: String,
    pending: i64,
}

async fn dashboard(core: &Core, s: &Scope) -> Result<Dashboard> {
    core.scope(s.clone())
        .project_read_with(async |c, scope, project, _| {
            let pending = query_scalar("SELECT count(*) FROM outbox WHERE project=$1")
                .bind(scope.project_id())
                .fetch_one(c)
                .await?;
            Ok(Dashboard {
                project: project.name,
                pending,
            })
        })
        .await
}

async fn run(db: Database) -> Result<()> {
    let core = Core::init(db, Writers).await?;
    // In a real host these IDs come from trusted provisioning and authentication.
    let scope = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    core.host_transaction(true, async |c| {
        for ddl in [
            "CREATE TABLE writers(project TEXT, actor TEXT, PRIMARY KEY(project,actor))",
            "CREATE TABLE journal(project TEXT, actor TEXT, id TEXT, data TEXT, PRIMARY KEY(project,actor,id))",
            "CREATE TABLE outbox(project TEXT, item BIGINT, PRIMARY KEY(project,item))",
        ] { query(ddl).execute(&mut *c).await?; }
        Ok(())
    }).await?;
    core.provision_with(
        &scope,
        "Team",
        "",
        async |_| Ok(None),
        async |c| {
            query("INSERT INTO writers VALUES ($1,$2)")
                .bind(scope.project_id())
                .bind(scope.actor_id())
                .execute(c)
                .await?;
            Ok(())
        },
    )
    .await?;
    let create = async |simulate_failure| {
        let log = Log {
            scope: &scope,
            id: "pack",
            simulate_failure,
        };
        let command = Command::Work(work::Mutation::Create(work::Create {
            title: "Pack tools".into(),
            ..Default::default()
        }));
        core.mutate_with(&scope, log.id, command, &log).await
    };
    assert!(create(true).await.unwrap_err().is_host());
    let engine = core.scope(scope.clone());
    assert!(engine.work_find(Default::default()).await?.items.is_empty());
    assert_eq!(dashboard(&core, &scope).await?.pending, 0);
    let saved = create(false).await?;
    assert!(!saved.replayed);
    let again = create(false).await?;
    assert!(again.replayed && saved.outcome == again.outcome);
    assert_eq!(engine.work_find(Default::default()).await?.items.len(), 1);
    assert_eq!(
        dashboard(&core, &scope).await?,
        Dashboard {
            project: "Team".into(),
            pending: 1
        }
    );
    core.host_transaction(true, async |c| {
        query("DELETE FROM writers WHERE project=$1 AND actor=$2")
            .bind(scope.project_id())
            .bind(scope.actor_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    assert_eq!(
        create(false).await.unwrap_err().code(),
        "resource_unavailable"
    );
    assert_eq!(
        dashboard(&core, &scope).await.unwrap_err().code(),
        "resource_unavailable"
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let result = run(Database::Sqlite(dir.path().join("team.sqlite"))).await;
    dir.close()?;
    result
}
