//! A local owner's edit session in a fresh, dedicated SQLite database.
use fourdt_core::{
    Command, Database, Engine, MutationOutcome, Result, WorkChange,
    error::VersionTarget,
    knowledge::{self, Mutation as Document},
    search::{Scope, Search, SearchHit},
    work::{self, Mutation, Plan, Request, RowError, WorkView},
};

fn rename(item: i64, expected_version: i64, title: &str) -> Command {
    Command::Work(Mutation::Plan {
        item,
        expected_version,
        action: Plan::Update {
            patch: work::Patch {
                title: Some(title.into()),
                ..Default::default()
            },
        },
    })
}

async fn session(db: Database) -> Result<()> {
    let app = Engine::init(db.clone(), "Workshop", "").await?;
    assert_eq!(app.project().await?.name, "Workshop");
    app.mutate(
        "guide",
        Command::Knowledge(Document::Create {
            record: knowledge::Record {
                key: "guide".into(),
                title: "Packing checklist".into(),
                body: "Bring tools".into(),
                ..Default::default()
            },
            parents: vec![],
        }),
    )
    .await?;
    let created = app
        .mutate(
            "job",
            Command::Work(Mutation::Create(work::Create {
                title: "Pack".into(),
                ..Default::default()
            })),
        )
        .await?;
    let MutationOutcome::Work(WorkChange::Create { task, .. }) = created.outcome else {
        unreachable!()
    };
    let hits = app
        .search(Search {
            query: "packing".into(),
            scope: Scope::Knowledge,
            lifecycle: Default::default(),
            limit: None,
            after: None,
        })
        .await?;
    assert!(matches!(&hits.items[..], [SearchHit::Knowledge(doc)] if doc.key == "guide"));
    let item = task.item;
    let request = Request { item, read: None };
    let mut rows = app
        .work_get(vec![
            request,
            Request {
                item: item + 1,
                read: None,
            },
        ])
        .await?;
    assert!(matches!(rows[1].result, Err(RowError::ResourceUnavailable)));
    let Ok(WorkView::Card(first)) = rows.remove(0).result else {
        unreachable!()
    };
    let version = first.card.version;
    app.mutate("tools", rename(item, version, "Pack tools"))
        .await?;
    let conflict = app
        .mutate("food", rename(item, version, "Pack food"))
        .await
        .unwrap_err();
    assert_eq!(conflict.version_target(), Some(VersionTarget::Task));

    // Reconcile the two intentions only after reading the competing edit.
    let mut current = app.work_get(vec![Request { item, read: None }]).await?;
    let Ok(WorkView::Card(latest)) = current.remove(0).result else {
        unreachable!()
    };
    assert_eq!(conflict.current_version(), Some(latest.card.version));
    assert_eq!(latest.card.title, "Pack tools");
    let merged = || rename(item, latest.card.version, "Pack tools and food");
    let saved = app.mutate("combined", merged()).await?;
    assert!(
        matches!(&saved.outcome, MutationOutcome::Work(WorkChange::Plan(t))
        if t.changed && t.item == item && t.version == latest.card.version + 1)
    );
    drop(app);
    let reopened = Engine::open(db).await?;
    let retry = reopened.mutate("combined", merged()).await?;
    assert!(retry.replayed && retry.outcome == saved.outcome);
    assert_eq!(
        reopened.resume().await?.work[0].title,
        "Pack tools and food"
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let result = session(Database::Sqlite(dir.path().join("workshop.sqlite"))).await;
    dir.close()?;
    result
}
