use super::*;
use crate::knowledge::Record;
use crate::{Command, Database, work};
use serde_json::{Value, json};
use std::cell::RefCell;

// The test runs on a single-threaded runtime. Observe the real builders,
// independently of how many results the caller ultimately keeps.
thread_local! {
    static LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static RENDERS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn loaded(key: &str) {
    LOADS.with_borrow_mut(|v| v.push(key.into()));
}

pub(super) fn rendered(key: String) {
    RENDERS.with_borrow_mut(|v| v.push(key));
}

#[tokio::test]
async fn only_page_members_are_rendered() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.sqlite");
    let engine = Engine::init(Database::Sqlite(path), "Pages", "").await?;
    let result = check_pages(&engine).await;
    drop(engine);
    dir.close()?;
    result
}

async fn check_pages(engine: &Engine) -> Result<()> {
    // Equal weights and textual keys put a rejected candidate before,
    // between and after the three phrase matches.
    for i in 1..=7 {
        let title = if i % 2 == 0 {
            "Atlas check"
        } else {
            "Atlas other check"
        };
        engine
            .mutate(
                &format!("doc-{i}"),
                Command::Knowledge(knowledge::Mutation::Create {
                    record: Record {
                        key: format!("doc-{i}"),
                        title: title.into(),
                        body: "Notes".into(),
                        ..Default::default()
                    },
                    parents: vec![],
                }),
            )
            .await?;
        engine
            .mutate(
                &format!("task-{i}"),
                Command::Work(work::Mutation::Create(work::Create {
                    title: title.into(),
                    ..Default::default()
                })),
            )
            .await?;
    }
    for scope in ["knowledge", "work"] {
        let key = |i: usize| {
            if scope == "work" {
                i.to_string()
            } else {
                format!("doc-{i}")
            }
        };
        for quoted in [true, false] {
            let query = if quoted {
                r#""atlas check""#
            } else {
                "atlas check"
            };
            let expected = if quoted {
                vec![2, 4, 6]
            } else {
                (1..=7).collect()
            };
            let mut after = Value::Null;
            for (offset, &i) in expected.iter().enumerate() {
                LOADS.take();
                RENDERS.take();
                let page = engine
                    .search(serde_json::from_value(json!({
                        "scope":scope, "query":query, "limit":1, "after":after
                    }))?)
                    .await?;
                let page = json!(page);
                assert_eq!(page["items"].as_array().unwrap().len(), 1);
                let row = &page["items"][0];
                if scope == "work" {
                    assert_eq!(row["item"], i);
                    assert_eq!(row["fragment"]["field"], "title");
                } else {
                    assert_eq!(row["key"], key(i));
                    assert!(row["fragment"].is_null());
                }
                assert_eq!(RENDERS.take(), [key(i)], "{scope} {query} page {offset}");
                let loads = if quoted {
                    // Read through the next real match, or exhaust the candidates.
                    (1..=(i + 2).min(7)).map(key).collect()
                } else {
                    vec![key(i)]
                };
                assert_eq!(LOADS.take(), loads, "{scope} {query} page {offset}");
                let next = &page["nextCursor"];
                if offset + 1 == expected.len() {
                    assert_eq!(next, &Value::Null);
                } else {
                    assert!(!next.as_str().unwrap().is_empty());
                    assert_ne!(next, &after, "cursor stalled on {scope} page {offset}");
                }
                after = next.clone();
            }
        }
    }
    Ok(())
}
