//! Read typed search and Work pages using only the external host API.
use super::*;
use fourdt_core::{
    Page,
    search::{Scope as Area, Search},
    work::{Find, SearchField, Sort, WorkList},
};

fn request(scope: Area, query: &str, after: Option<String>) -> Search {
    Search {
        scope,
        query: query.into(),
        lifecycle: Default::default(),
        limit: Some(1),
        after,
    }
}

pub(super) async fn exercise(core: &Core) -> Result<()> {
    let scope = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &scope, "Search").await?;
    let e = core.scope(scope.clone());
    for (key, body) in [("other", "visible"), ("hidden", "private")] {
        e.mutate(
            key,
            Command::Knowledge(knowledge::Mutation::Create {
                record: knowledge::Record {
                    key: key.into(),
                    title: key.into(),
                    body: format!("Notes\n{body} поиск invoice"),
                    ..Default::default()
                },
                parents: vec![],
            }),
        )
        .await?;
    }
    for (id, parent) in [("root", None), ("child", Some(1))] {
        e.mutate(
            id,
            Command::Work(work::Mutation::Create(work::Create {
                title: id.into(),
                parent,
                description: Some(format!("Notes\n{} invoice", "я".repeat(70))),
                ..Default::default()
            })),
        )
        .await?;
    }
    let query = "\"поиск invoice\"";
    let page: Page<SearchHit> = e.search(request(Area::Knowledge, query, None)).await?;
    let [SearchHit::Knowledge(doc)] = page.items.as_slice() else {
        panic!("expected first document")
    };
    assert_eq!((doc.key.as_str(), doc.version), ("hidden", 1));
    let snippet = doc.fragment.as_ref().unwrap();
    assert_eq!(
        (snippet.line, snippet.text.as_str()),
        (2, "private поиск invoice")
    );
    let cursor = page.next_cursor.unwrap();
    for bad in [
        request(Area::Knowledge, query, Some("broken".into())),
        request(Area::Work, query, Some(cursor.clone())),
        request(Area::Knowledge, "invoice", Some(cursor.clone())),
    ] {
        assert_eq!(
            Failure::from(&e.search(bad).await.unwrap_err()).code,
            "invalid_cursor"
        );
    }
    let last = e
        .search(request(Area::Knowledge, query, Some(cursor.clone())))
        .await?;
    assert!(last.next_cursor.is_none());
    assert!(matches!(last.items.as_slice(), [SearchHit::Knowledge(hit)] if hit.key == "other"));
    core.host_transaction(true, async |c| query_member_limit(c, &scope).await)
        .await?;
    let stale = e
        .search(request(Area::Knowledge, query, Some(cursor)))
        .await
        .unwrap_err();
    assert_eq!(Failure::from(&stale).code, "invalid_cursor");
    assert_eq!(e.search(request(Area::Knowledge, query, None)).await?, last);
    let report = verify(core, &scope).await?;
    assert_eq!(
        (report.knowledge, report.knowledge_revisions, report.tasks),
        (2, 2, 2)
    );
    let empty = e.search(request(Area::Knowledge, "private", None)).await?;
    assert!(empty.items.is_empty() && empty.next_cursor.is_none());

    let tasks = e.search(request(Area::Work, "invocie", None)).await?;
    let [SearchHit::Work(task)] = tasks.items.as_slice() else {
        panic!("expected task")
    };
    assert!(task.approximate && tasks.next_cursor.is_some());
    let f = task.fragment.as_ref().unwrap();
    assert_eq!(
        (f.field, f.line, f.offset),
        (SearchField::Description, 2, 11)
    );
    assert_eq!(f.text, format!("{} invoice", "я".repeat(59)));

    let all: WorkList = e
        .work_find(Find {
            query: Some("voice".into()),
            ..Default::default()
        })
        .await?;
    assert_eq!(all.items.len(), 2);
    assert!(all.order_version.is_none() && all.next_cursor.is_none());
    for row in all.items {
        assert_eq!(row.matched.unwrap().field, SearchField::Description);
        assert!(row.attention.is_empty() && row.primary_attention.is_none());
    }
    for (parent, item) in [(None, 1), (Some(1), 2)] {
        let list = e
            .work_find(Find {
                parent: Some(parent),
                sort: Sort::Manual,
                ..Default::default()
            })
            .await?;
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].task.item, item);
        assert_eq!(list.items[0].task.parent, parent);
        assert!(list.items[0].matched.is_none() && list.order_version.is_some());
        assert_eq!(list.epic_order_version, all.epic_order_version);
    }
    Ok(())
}

async fn query_member_limit(c: &mut AnyConnection, scope: &Scope) -> Result<()> {
    query("UPDATE members SET limited=1 WHERE project=$1 AND actor=$2")
        .bind(scope.project_id())
        .bind(scope.actor_id())
        .execute(c)
        .await?;
    Ok(())
}
