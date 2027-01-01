//! Inject individually well-formed but contradictory answers at the host boundary.
use super::*;
use fourdt_core::{
    KnowledgeChange,
    knowledge::Mutation as Doc,
    work::{Execute, Mutation as M},
};
use serde_json::json;

struct Damaged<'a>(&'a Log<'a>, &'a str, Value);

impl Journal for Damaged<'_> {
    async fn replay(&self, c: &mut AnyConnection) -> Result<Option<Receipt>> {
        let mut row = serde_json::to_value(self.0.replay(c).await?.unwrap())?;
        let field = row["answer"].pointer_mut(self.1).unwrap();
        assert_ne!(field, &self.2);
        *field = self.2.clone();
        Ok(Some(serde_json::from_value(row)?))
    }
    async fn effects(&self, _: &mut AnyConnection, _: &Effects) -> Result<()> {
        panic!("effects on replay")
    }
    async fn record(&self, _: &mut AnyConnection, _: &Receipt) -> Result<()> {
        panic!("record on replay")
    }
}

async fn check(
    core: &Core,
    s: &Scope,
    id: &str,
    make: impl Fn() -> Command,
    changes: &[(&str, Value)],
) -> Result<MutationOutcome> {
    let log = Log {
        scope: s,
        id,
        fault: Fault::None,
    };
    let first = core.mutate_with(s, id, make(), &log).await?;
    assert!(!first.replayed);
    let before = verify(core, s).await?;
    let rows = mutations::receipts(core, s).await?;
    let effects = snapshot(core, s).await?;
    for (path, value) in changes {
        let bad = Damaged(&log, path, value.clone());
        let err = core.mutate_with(s, id, make(), &bad).await.unwrap_err();
        assert_eq!(
            Failure::from(&err).code,
            "invalid_receipt_result",
            "{id} {path}"
        );
        assert_eq!(before, verify(core, s).await?);
        assert_eq!(effects, snapshot(core, s).await?);
        assert_eq!(rows, mutations::receipts(core, s).await?);
        println!("PASS invalid_receipt_result {id} {path} {value}");
    }
    let retry = core.mutate_with(s, id, make(), &log).await?;
    assert!(retry.replayed);
    assert_eq!(retry.outcome, first.outcome);
    Ok(first.outcome)
}

pub(super) async fn exercise(core: &Core) -> Result<()> {
    let s = &Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, s, "Receipts").await?;
    check(
        core,
        s,
        "create",
        || task("first"),
        &[
            ("/status", json!("done")),
            ("/basisVersion", json!(9)),
            ("/outcomeVersion", json!(2)),
            ("/version", json!(2)),
            ("/status", json!("unknown")),
        ],
    )
    .await?;
    check(core, s, "second", || task("second"), &[]).await?;
    let mut ids = vec![];
    for item in [1, 2] {
        let submit = || {
            Command::Work(M::Execute {
                item,
                expected_version: 1,
                action: Execute::Submit {
                    report: work::Submission::New {
                        result: "ready".into(),
                        verification: "checked".into(),
                        materials: vec![],
                    },
                },
            })
        };
        let outcome = check(
            core,
            s,
            &format!("submit-{item}"),
            submit,
            &[
                ("/result/reportCurrent", json!(false)),
                ("/status", json!("blocked")),
            ],
        )
        .await?;
        let MutationOutcome::Work(WorkChange::Execute(t)) = outcome else {
            panic!()
        };
        ids.push(t.result.unwrap().report().unwrap().report_id.clone());
    }
    check(
        core,
        s,
        "accept",
        || {
            Command::Work(M::Execute {
                item: 1,
                expected_version: 2,
                action: Execute::Accept {
                    report_id: ids[0].clone(),
                    comment: None,
                },
            })
        },
        &[
            ("/result/reportId", json!(ids[1])),
            ("/result", Value::Null),
            ("/result/state", json!("completed")),
            ("/result/reportCurrent", json!(false)),
        ],
    )
    .await?;
    check(
        core,
        s,
        "rework",
        || {
            Command::Work(M::Execute {
                item: 2,
                expected_version: 2,
                action: Execute::Rework {
                    report_id: ids[1].clone(),
                    feedback: "redo".into(),
                },
            })
        },
        &[
            ("/result/reportId", json!(ids[0])),
            ("/result/state", json!("reported")),
        ],
    )
    .await?;
    check(
        core,
        s,
        "resubmit",
        || {
            Command::Work(M::Execute {
                item: 2,
                expected_version: 3,
                action: Execute::Submit {
                    report: work::Submission::New {
                        result: "updated".into(),
                        verification: "checked".into(),
                        materials: vec![],
                    },
                },
            })
        },
        &[],
    )
    .await?;
    let withdrawn = check(
        core,
        s,
        "withdraw",
        || {
            Command::Work(M::Execute {
                item: 2,
                expected_version: 4,
                action: Execute::WithdrawReview {
                    reason: "recall".into(),
                },
            })
        },
        &[("/result", Value::Null)],
    )
    .await?;
    let MutationOutcome::Work(WorkChange::Execute(t)) = withdrawn else {
        panic!()
    };
    let saved = t.result.unwrap().report().unwrap().report_id.clone();
    check(
        core,
        s,
        "existing",
        || {
            Command::Work(M::Execute {
                item: 2,
                expected_version: 5,
                action: Execute::Submit {
                    report: work::Submission::Existing {
                        report_id: saved.clone(),
                    },
                },
            })
        },
        &[("/result/reportId", json!(ids[1]))],
    )
    .await?;
    check(
        core,
        s,
        "brief",
        || Command::UpdateProject {
            version: 1,
            reason: "edit".into(),
            patch: ProjectPatch {
                brief: Some("new".into()),
                ..Default::default()
            },
        },
        &[
            ("/changedFields", json!(["name"])),
            ("/changedFields", json!(["brief", "brief"])),
        ],
    )
    .await?;
    check(
        core,
        s,
        "two-fields",
        || Command::UpdateProject {
            version: 2,
            reason: "edit".into(),
            patch: ProjectPatch {
                name: Some("Updated".into()),
                brief: Some("later".into()),
                ..Default::default()
            },
        },
        &[("/changedFields", json!(["brief", "name"]))],
    )
    .await?;
    for key in ["parent", "child"] {
        core.scope(s.clone())
            .mutate(
                key,
                Command::Knowledge(Doc::Create {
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
    for (id, add, version, actual) in [
        ("add", true, 0, 1),
        ("remove", false, 1, 2),
        ("relink", true, 0, 3),
    ] {
        let link = || {
            Command::Knowledge(Doc::Link {
                key: "child".into(),
                parent: "parent".into(),
                add,
                version,
            })
        };
        let outcome = check(
            core,
            s,
            id,
            link,
            &[("/edgeVersion", json!(if add { 0 } else { 99 }))],
        )
        .await?;
        assert!(
            matches!(outcome,MutationOutcome::Knowledge(KnowledgeChange::Link(l)) if l.edge_version==actual)
        );
    }
    let engine = core.scope(s.clone());
    let bundle = engine.export(None, true).await?;
    let plan = engine.import_preview(&bundle, None).await?;
    let bytes = bundle.encode(false)?;
    check(
        core,
        s,
        "import",
        || {
            Command::Knowledge(Doc::Import(Box::new(knowledge::transfer::Import {
                bundle: knowledge::transfer::Bundle::decode(bytes.as_slice()).unwrap(),
                parent: None,
                plan_hash: plan.plan_hash.clone(),
                resolutions: Default::default(),
            })))
        },
        &[("/keys/child", json!("other")), ("/linksCreated", json!(2))],
    )
    .await?;
    Ok(())
}
