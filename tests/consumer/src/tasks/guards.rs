use super::*;

pub(super) async fn exercise(core: &Core, pg: bool) -> Result<()> {
    use work::{Execute, Submission};
    let db = if pg { "PostgreSQL" } else { "SQLite" };
    let s = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &s, "Card guards").await?;
    let e = core.scope(s.clone());
    for (name, parent) in [
        ("Parent", None),
        ("Child", Some(1)),
        ("Report", None),
        ("Leaf", Some(2)),
        ("Control", None),
    ] {
        change(
            &e,
            M::Create(work::Create {
                title: name.into(),
                parent,
                requires_review: Some(name == "Report"),
                ..Default::default()
            }),
        )
        .await?;
    }
    let execute = async |item: i64, action: Execute| {
        change(
            &e,
            M::Execute {
                item,
                expected_version: card(&e, item).await?.version,
                action,
            },
        )
        .await
    };
    let reopen = || Execute::Start {
        reason: Some("New work".into()),
    };
    execute(
        4,
        Execute::Cancel {
            reason: "Deferred".into(),
        },
    )
    .await?;
    for (item, child) in [(2, 4), (1, 2)] {
        assert!(card(&e, child).await?.actions.unwrap()[&Action::Start].allowed);
        execute(item, Execute::Complete { comment: None }).await?;
    }
    let closed = || {
        vec![
            plain(4),
            plain(1),
            plain(2),
            request(4, history(None)),
            request(2, history(None)),
        ]
    };
    let rows = e.work_get(closed()).await?;
    let snapshot = serde_json::to_string(&rows)?;
    for (row, item) in rows.iter().zip([4, 1, 2]) {
        let V::Card(c) = row.result.as_ref().unwrap() else {
            panic!()
        };
        let start = &c.card.actions.as_ref().unwrap()[&Action::Start];
        if item == 1 {
            assert!(start.allowed);
            continue;
        }
        assert!(!start.allowed);
        assert_eq!(start.reasons, [Denial::AncestorClosed]);
        let err = change(
            &e,
            M::Execute {
                item,
                expected_version: c.card.version,
                action: reopen(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(Failure::from(&err).code, "ancestor_closed");
        assert_eq!(
            serde_json::to_string(&e.work_get(closed()).await?)?,
            snapshot
        );
        println!("{db} item {item} Start {start:?}, command=ancestor_closed, unchanged");
    }
    execute(1, reopen()).await?;
    assert!(!card(&e, 4).await?.actions.unwrap()[&Action::Start].allowed);
    for item in [2, 4] {
        assert!(card(&e, item).await?.actions.unwrap()[&Action::Start].allowed);
        execute(item, reopen()).await?;
    }
    e.mutate(
        "evidence",
        Command::Knowledge(knowledge::Mutation::Create {
            record: knowledge::Record {
                key: "restricted-guide".into(),
                title: "Private".into(),
                body: "Original".into(),
                ..Default::default()
            },
            parents: vec![],
        }),
    )
    .await?;
    let materials = || {
        vec![work::Material::Knowledge {
            key: "restricted-guide".into(),
            label: Some("hidden-caption".into()),
        }]
    };
    change(
        &e,
        M::Activity {
            item: 3,
            action: work::Activity::Comment {
                body: "See file".into(),
                materials: materials(),
            },
        },
    )
    .await?;
    execute(
        3,
        Execute::Submit {
            report: Submission::New {
                result: "Delivered".into(),
                verification: "Tested".into(),
                materials: materials(),
            },
        },
    )
    .await?;
    let V::Report(visible) = view(&e, 3, R::CurrentReport).await? else {
        panic!()
    };
    let id = visible.report_id.clone();
    let [
        work::SavedMaterial::Knowledge {
            record_id,
            version: 1,
            text_version: 1,
            ..
        },
    ] = visible.materials.as_slice()
    else {
        panic!()
    };
    let toggle = async |limited: i64| {
        core.host_transaction(true, async |c| {
            query("UPDATE members SET limited=$1 WHERE project=$2 AND actor=$3")
                .bind(limited)
                .bind(s.project_id())
                .bind(s.actor_id())
                .execute(c)
                .await?;
            Ok(())
        })
        .await
    };
    let clean = || Execute::Submit {
        report: Submission::New {
            result: "Ready".into(),
            verification: "Checked".into(),
            materials: vec![],
        },
    };
    execute(5, clean()).await?;
    let before = card(&e, 3).await?;
    assert!(before.actions.as_ref().unwrap()[&Action::Accept].allowed);
    toggle(1).await?;
    let requests = || {
        vec![
            request(
                3,
                R::Card {
                    recent_activity: Some(10),
                },
            ),
            request(
                3,
                R::Report {
                    report_id: id.clone(),
                },
            ),
            request(3, R::CurrentReport),
            plain(5),
            request(
                3,
                R::Activity {
                    cycle_id: None,
                    limit: Some(100),
                    after: None,
                },
            ),
        ]
    };
    let rows = e
        .work_get_with(requests(), async |_, rows| Ok(rows))
        .await?;
    let V::Card(control) = rows[3].result.as_ref().unwrap() else {
        panic!()
    };
    for action in [Action::Accept, Action::Rework] {
        assert!(control.card.actions.as_ref().unwrap()[&action].allowed);
    }
    let wire = serde_json::to_string(&rows)?;
    assert!(
        !wire.contains("restricted-guide")
            && !wire.contains("hidden-caption")
            && !wire.contains(record_id)
    );
    assert_eq!(wire.matches("\"unavailable\"").count(), 4);
    let V::Card(after) = rows[0].result.as_ref().unwrap() else {
        panic!()
    };
    assert_eq!(before.version, after.card.version);
    let accept = || Execute::Accept {
        report_id: id.clone(),
        comment: Some("checked".into()),
    };
    assert!(after.card.actions.as_ref().unwrap()[&Action::WithdrawReview].allowed);
    let rework = || Execute::Rework {
        report_id: id.clone(),
        feedback: "fix".into(),
    };
    for (action, cmd) in [(Action::Accept, accept()), (Action::Rework, rework())] {
        let advice = &after.card.actions.as_ref().unwrap()[&action];
        assert!(!advice.allowed);
        assert_eq!(advice.reasons, [Denial::ResourceUnavailable]);
        let fail = change(
            &e,
            M::Execute {
                item: 3,
                expected_version: after.card.version,
                action: cmd,
            },
        )
        .await
        .unwrap_err();
        let code = Failure::from(&fail).code;
        println!(
            "{db}: write retained, Knowledge grant revoked, {action:?} {advice:?}, command={code}"
        );
        assert_eq!(code, "resource_unavailable");
        assert_eq!(serde_json::to_string(&e.work_get(requests()).await?)?, wire);
    }
    toggle(0).await?;
    let V::Report(restored) = view(&e, 3, R::CurrentReport).await? else {
        panic!()
    };
    assert_eq!(restored.report_id, id);
    assert!(
        matches!(&restored.materials[0],work::SavedMaterial::Knowledge{record_id:r,version:1,text_version:1,..} if r==record_id)
    );
    let restored = card(&e, 3).await?;
    for action in [Action::Accept, Action::Rework] {
        assert!(restored.actions.as_ref().unwrap()[&action].allowed);
    }
    change(
        &e,
        M::Execute {
            item: 3,
            expected_version: after.card.version,
            action: rework(),
        },
    )
    .await?;
    toggle(1).await?;
    assert!(card(&e, 3).await?.actions.unwrap()[&Action::Submit].allowed);
    execute(3, clean()).await?;
    let V::Report(new) = view(&e, 3, R::CurrentReport).await? else {
        panic!()
    };
    assert_ne!(new.report_id, id);
    for action in [Action::Accept, Action::Rework] {
        assert!(card(&e, 3).await?.actions.unwrap()[&action].allowed);
    }
    execute(
        3,
        Execute::Accept {
            report_id: new.report_id.clone(),
            comment: None,
        },
    )
    .await?;
    println!(
        "{db} PASS reopened chain, redaction, unchanged refusals, restored review and new submission"
    );
    Ok(())
}
