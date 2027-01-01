#![cfg(feature = "web-api")]

use axum::body::to_bytes;
use fourdt_core::Result;
use fourdt_core::{Command, Engine, web_api, work};
use serde_json::{Value, json};

enum Host {
    Project(Engine),
    Empty,
    Denied,
    Row(Value),
}

impl web_api::Host for Host {
    fn engine(&self) -> Engine {
        match self {
            Self::Project(engine) => engine.clone(),
            _ => unreachable!(),
        }
    }

    async fn cards(&self, items: Vec<work::Request>) -> Result<Vec<Value>> {
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item, 7);
        match self {
            Self::Project(_) => unreachable!(),
            Self::Empty => Ok(vec![]),
            Self::Denied => Err(fourdt_core::Error::from_code("permission_denied")),
            Self::Row(row) => {
                if row.get("references").is_some() {
                    assert!(matches!(&items[0].read, Some(work::Read::References {
                        limit: Some(2), after: Some(cursor)
                    }) if cursor == "next"));
                } else {
                    assert!(matches!(
                        &items[0].read,
                        None | Some(work::Read::Card {
                            recent_activity: None
                        })
                    ));
                }
                Ok(vec![row.clone()])
            }
        }
    }

    async fn graph(&self, _: &str) -> Result<Value> {
        unreachable!()
    }

    async fn commit(&self, _: &str, cmd: Command) -> Result<Value> {
        if matches!(self, Self::Denied) {
            return Err(fourdt_core::Error::host());
        }
        Ok(json!(cmd))
    }
}

async fn request(host: &Host, method: &str, path: &[&str], body: Value) -> (u16, Value) {
    let response = web_api::route(host, method, path, body)
        .await
        .unwrap_or_else(web_api::failure);
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn check_cards(method: &str, path: &[&str], body: Value, row: Value) {
    let normal = Host::Row(row.clone());
    assert_eq!(
        request(&normal, method, path, body.clone()).await,
        (200, row)
    );
    let (status, data) = request(&Host::Denied, method, path, body.clone()).await;
    assert_eq!(status, 403);
    assert_eq!(data["error"]["code"], "permission_denied");
    let (status, data) = request(&Host::Empty, method, path, body).await;
    assert_eq!(status, 404);
    assert_eq!(
        data,
        json!({"error":{"code":"resource_unavailable",
        "kind":"access","retryable":false}})
    );
}

#[tokio::test]
async fn single_card() {
    check_cards(
        "GET",
        &["work", "7"],
        json!({}),
        json!({"item":7,"card":{"item":7}}),
    )
    .await;
}

#[tokio::test]
async fn work_references() {
    check_cards(
        "POST",
        &["relations", "find"],
        json!({"entity":{"type":"work","item":7},"limit":2,"after":"next"}),
        json!({"item":7,"references":[],"nextCursor":null}),
    )
    .await;
}

#[tokio::test]
async fn malformed_name_must_not_become_rule_only() {
    let valid = json!({"clientMutationId":"m","expectedVersion":1,"patch":{"requireReviewByDefault":false}});
    let (status, data) = request(&Host::Empty, "PATCH", &[], valid).await;
    assert_eq!(status, 200, "{data}");
    let valid = json!({"clientMutationId":"m","expectedVersion":1,"patch":{"requireReviewByDefault":false}});
    assert_eq!(
        request(&Host::Denied, "PATCH", &[], valid).await,
        (
            400,
            json!({"error":{"code":"invalid_request","kind":"invalid","retryable":false}})
        )
    );
    let body = json!({"clientMutationId":"m","expectedVersion":1,"patch":{"name":null,"requireReviewByDefault":false}});
    let (status, data) = request(&Host::Empty, "PATCH", &[], body).await;
    assert_eq!(status, 400, "{data}");
    assert_eq!(data["error"]["code"], "invalid_input");
}

#[tokio::test]
async fn scoped_project_reads() -> Result<()> {
    use fourdt_core::{
        Core, Database, Decision, ExecutionContext, Grants, Permission, Policy, knowledge::Access,
    };
    use sqlx::AnyConnection;
    use uuid::Uuid;

    struct Members(String);
    impl Policy for Members {
        fn knowledge<'a>(
            &'a self,
            _: &'a mut AnyConnection,
            _: &'a ExecutionContext,
        ) -> Grants<'a> {
            Box::pin(async { Ok(Access::All) })
        }
        fn allows<'a>(
            &'a self,
            _: &'a mut AnyConnection,
            scope: &'a ExecutionContext,
            permission: Permission,
        ) -> Decision<'a> {
            Box::pin(
                async move { Ok(permission == Permission::Read || scope.actor_id() == self.0) },
            )
        }
    }

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.sqlite");
    let id = Uuid::new_v4();
    let owner = ExecutionContext::new(id, Uuid::new_v4());
    let core = Core::init(Database::Sqlite(path), Members(owner.actor_id().into())).await?;
    core.provision(&owner, "Host", "").await?;
    let e = core.scope(owner);
    let admin = Host::Project(e.clone());
    let reader = Host::Project(core.scope(ExecutionContext::new(id, Uuid::new_v4())));
    assert_eq!(
        request(&reader, "GET", &[], json!({})).await,
        (200, json!(e.project().await?))
    );
    for (method, route, input, expected) in [
        (
            "GET",
            &["history"][..],
            json!({}),
            json!(e.project_history(None).await?),
        ),
        (
            "GET",
            &["revision"][..],
            json!({"version":1}),
            json!(e.project_revision(1).await?),
        ),
        (
            "POST",
            &["restore", "preview"][..],
            json!({"expectedVersion":1,"sourceVersion":1}),
            json!(e.project_restore_preview(1, 1).await?),
        ),
    ] {
        assert_eq!(
            request(&admin, method, route, input.clone()).await,
            (200, expected)
        );
        assert_eq!(
            request(&reader, method, route, input).await,
            (
                404,
                json!({"error":{"code":"resource_unavailable","kind":"access","retryable":false}})
            )
        );
    }
    drop((admin, reader, e, core));
    dir.close()?;
    Ok(())
}
