//! Owner-only Standalone operations on disposable installations.
use fourdt_core::Result;
use fourdt_core::{Command, Database, Engine, ProjectReport, maintenance, work};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let result = run(temp.path()).await;
    temp.close()?;
    result
}

async fn run(dir: &std::path::Path) -> Result<()> {
    let db = match std::env::var("FOURDT_TEST_URL") {
        Ok(url) => Database::Postgres(url),
        Err(_) => Database::Sqlite(dir.join("source.sqlite")),
    };
    let owner = Engine::init(db.clone(), "Example", "").await?;
    let empty: ProjectReport = maintenance::doctor(db.clone()).await?;
    assert!(empty.ok && !empty.project_id.is_nil());
    assert_eq!(
        (empty.schema_version, empty.project_version, empty.next_item),
        (8, 1, 1)
    );
    assert_eq!(
        (
            empty.tasks,
            empty.activity,
            empty.knowledge,
            empty.knowledge_revisions
        ),
        (0, 0, 0, 0)
    );
    let create = || {
        Command::Work(work::Mutation::Create(work::Create {
            title: "Example".into(),
            ..Default::default()
        }))
    };
    let original = owner.mutate("first", create()).await?;
    let expected = ProjectReport {
        tasks: 1,
        activity: 1,
        next_item: 2,
        ..empty
    };
    assert_eq!(maintenance::doctor(db.clone()).await?, expected);
    let rebuilt = maintenance::reindex(db.clone()).await?;
    assert!(rebuilt.reindexed);
    assert_eq!(rebuilt.project, expected);
    let path = dir.join("backup.4dt");
    let backup = maintenance::backup(db.clone(), &path).await?;
    assert_eq!(backup.project, expected);
    assert_eq!(backup.bytes, path.metadata()?.len());
    let trial = maintenance::verify(&path).await?;
    assert_eq!(trial.project, expected);
    assert!(trial.rows > 1);
    let dest = Database::Sqlite(dir.join("restored.sqlite"));
    assert_eq!(maintenance::restore(dest.clone(), &path).await?, trial);
    let retry = Engine::open(dest).await?.mutate("first", create()).await?;
    assert!(retry.replayed && !original.replayed);
    assert_eq!(retry.outcome, original.outcome);
    let error = maintenance::restore(db.clone(), &path).await.unwrap_err();
    assert_eq!(error.code(), "restore_requires_empty_database");
    assert_eq!(maintenance::doctor(db).await?, expected);
    println!(
        "PASS owner reports, {} bytes, {} restored rows and replay",
        backup.bytes, trial.rows
    );
    Ok(())
}
