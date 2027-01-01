//! Read authorized Work results as an external host, without JSON selectors.
mod guards;
use super::*;
use work::{Action, Denial, Mutation as M, Read as R, Request, RowError, WorkView as V};

fn request(item: i64, read: R) -> Request {
    Request {
        item,
        read: Some(read),
    }
}
fn plain(item: i64) -> Request {
    Request { item, read: None }
}
fn history(after: Option<String>) -> R {
    R::Activity {
        cycle_id: None,
        limit: Some(1),
        after,
    }
}
async fn view(e: &Engine, item: i64, read: R) -> Result<V> {
    Ok(e.work_get(vec![request(item, read)])
        .await?
        .remove(0)
        .result
        .unwrap())
}
async fn card(e: &Engine, item: i64) -> Result<work::Card> {
    let V::Card(c) = view(
        e,
        item,
        R::Card {
            recent_activity: None,
        },
    )
    .await?
    else {
        panic!()
    };
    assert!(c.activity.is_none() && c.knowledge_count.is_none());
    Ok(c.card)
}
async fn change(e: &Engine, m: M) -> Result<()> {
    let plan = if let M::Plan {
        item,
        expected_version: version,
        ..
    } = &m
    {
        Some((*item, *version))
    } else {
        None
    };
    let answer = e
        .mutate(&Uuid::new_v4().to_string(), Command::Work(m))
        .await?;
    if let Some((item, version)) = plan {
        let MutationOutcome::Work(WorkChange::Plan(t)) = answer.outcome else {
            panic!()
        };
        assert_eq!((t.item, t.version), (item, version + i64::from(t.changed)));
        assert_eq!(t.version, card(e, item).await?.version);
    }
    Ok(())
}
async fn graph(e: &Engine) -> Result<()> {
    for i in 2..=5 {
        change(
            e,
            M::Create(work::Create {
                title: format!("Task {i}"),
                parent: (i < 4).then_some(1),
                ..Default::default()
            }),
        )
        .await?;
    }
    for i in [4, 5] {
        for target in [2, 3] {
            change(
                e,
                M::Plan {
                    item: i,
                    expected_version: card(e, i).await?.version,
                    action: work::Plan::Dependency {
                        operation: work::Operation::Add,
                        depends_on: target,
                    },
                },
            )
            .await?;
        }
    }
    for (item, expected) in [(1, [2, 3]), (4, [2, 3]), (2, [4, 5])] {
        let mut after = None;
        for n in expected {
            let read = match item {
                1 => R::Children {
                    limit: Some(1),
                    after,
                },
                4 => R::Dependencies {
                    limit: Some(1),
                    after,
                },
                _ => R::Dependents {
                    limit: Some(1),
                    after,
                },
            };
            let page = match (item, view(e, item, read).await?) {
                (1, V::Children(p)) | (4, V::Dependencies(p)) | (2, V::Dependents(p)) => p,
                _ => panic!(),
            };
            assert_eq!(page.items.len(), 1);
            assert_eq!(page.items[0].item, n);
            after = page.next_cursor;
            assert_eq!(after.is_some(), n == expected[0]);
        }
    }
    let blocked = card(e, 4).await?;
    assert_eq!(blocked.open_blockers, 2);
    assert_eq!(
        blocked.actions.unwrap()[&Action::Start].reasons,
        [Denial::Blockers, Denial::Dependencies]
    );
    let mut after = None;
    for dep in [3, 2] {
        let V::Blockers(p) = view(
            e,
            4,
            R::Blockers {
                cycle_id: Some(blocked.cycle_id.clone()),
                limit: Some(1),
                after,
            },
        )
        .await?
        else {
            panic!()
        };
        assert_eq!(p.items.len(), 1);
        assert!(
            matches!(p.items[0].obstacle,work::Condition::Dependency{depends_on} if depends_on==dep)
        );
        after = p.next_cursor;
        assert_eq!(after.is_some(), dep == 3);
    }
    change(
        e,
        M::Blocker {
            item: 5,
            expected_version: card(e, 5).await?.version,
            action: work::Blocker::Create {
                blocker: work::Obstacle::InputRequired {
                    question: "Which?".into(),
                },
                previous_blocker_id: None,
            },
        },
    )
    .await?;
    let V::Blockers(p) = view(
        e,
        5,
        R::Blockers {
            cycle_id: None,
            limit: None,
            after: None,
        },
    )
    .await?
    else {
        panic!()
    };
    let id = p.items[0].blocker_id.clone();
    assert_eq!(
        card(e, 5).await?.primary_attention,
        Some(work::Attention::InputRequired)
    );
    for body in ["first", "last"] {
        change(
            e,
            M::Blocker {
                item: 5,
                expected_version: card(e, 5).await?.version,
                action: work::Blocker::Answer {
                    blocker_id: id.clone(),
                    body: body.into(),
                    resolve: body == "last",
                },
            },
        )
        .await?;
    }
    let V::Blocker(b) = view(
        e,
        5,
        R::Blocker {
            blocker_id: id.clone(),
        },
    )
    .await?
    else {
        panic!()
    };
    assert_eq!(b.resolution.as_ref().unwrap().reason, "last");
    let mut after = None;
    for body in ["last", "first"] {
        let V::BlockerAnswers(p) = view(
            e,
            5,
            R::BlockerAnswers {
                blocker_id: id.clone(),
                limit: Some(1),
                after,
            },
        )
        .await?
        else {
            panic!()
        };
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].body, body);
        after = p.next_cursor;
        assert_eq!(after.is_some(), body == "last");
    }
    Ok(())
}

async fn batches(e: &Engine) -> Result<()> {
    let rows = e
        .work_get(vec![
            plain(1),
            request(
                2,
                R::Card {
                    recent_activity: Some(0),
                },
            ),
            request(1, history(Some("bad".into()))),
            plain(99),
            request(1, R::Plan),
            plain(3),
        ])
        .await?;
    assert_eq!(
        rows.iter().map(|r| r.item).collect::<Vec<_>>(),
        [1, 2, 1, 99, 1, 3]
    );
    let Ok(V::Card(c)) = &rows[0].result else {
        panic!()
    };
    assert!(matches!(
        rows[1].result,
        Err(RowError::InvalidActivityLimit)
    ));
    assert!(matches!(rows[2].result, Err(RowError::InvalidCursor)));
    assert!(matches!(rows[3].result, Err(RowError::ResourceUnavailable)));
    let Ok(V::Plan(p)) = &rows[4].result else {
        panic!()
    };
    assert!(matches!(rows[5].result, Ok(V::Card(_))));
    let c = &c.card;
    assert_eq!(
        (
            c.version,
            c.basis_version,
            c.outcome_version,
            c.order_version,
            &c.cycle_id,
            c.status
        ),
        (
            p.version,
            p.basis_version,
            p.outcome_version,
            p.order_version,
            &p.cycle_id,
            p.status
        )
    );
    assert_eq!(c.epic_order_version, Some(p.epic_order_version));
    assert!(c.requires_review && p.requires_review && c.outcome_truncated);
    assert_eq!(c.expected_outcome.as_ref().unwrap().chars().count(), 500);
    assert_eq!(
        p.expected_outcome.as_deref(),
        Some("界".repeat(501).as_str())
    );
    assert_eq!(
        c.actions.as_ref().unwrap()[&Action::Complete].reasons,
        [Denial::Review, Denial::Children]
    );
    for (batch, code) in [
        (vec![], "expected_1_to_10_requests"),
        ((1..=11).map(plain).collect(), "expected_1_to_10_requests"),
        (
            vec![
                plain(1),
                request(
                    1,
                    R::Card {
                        recent_activity: Some(1),
                    },
                ),
            ],
            "duplicate_work_read",
        ),
        (vec![plain(0)], "invalid_item"),
    ] {
        assert_eq!(e.work_get(batch).await.unwrap_err().code(), code);
    }
    Ok(())
}

async fn evidence(e: &Engine) -> Result<()> {
    for key in ["secret", "other"] {
        e.mutate(
            key,
            Command::Knowledge(knowledge::Mutation::Create {
                record: knowledge::Record {
                    key: key.into(),
                    title: key.into(),
                    body: "old".into(),
                    ..Default::default()
                },
                parents: vec![],
            }),
        )
        .await?;
        change(
            e,
            M::Relation(work::Relation::Add {
                from: work::Source::Work { item: 2 },
                to: work::Target::Knowledge { key: key.into() },
                kind: work::Kind::References,
            }),
        )
        .await?;
    }
    let mut after = None;
    for key in ["other", "secret"] {
        let V::References(p) = view(
            e,
            2,
            R::References {
                limit: Some(1),
                after,
            },
        )
        .await?
        else {
            panic!()
        };
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].key, key);
        after = p.next_cursor;
        assert_eq!(after.is_some(), key == "other");
    }
    let materials = || {
        vec![work::Material::Knowledge {
            key: "secret".into(),
            label: Some("caption".into()),
        }]
    };
    let execute = async |a| {
        change(
            e,
            M::Execute {
                item: 2,
                expected_version: card(e, 2).await?.version,
                action: a,
            },
        )
        .await
    };
    execute(work::Execute::Report {
        report: work::Report {
            result: "draft".into(),
            verification: "check".into(),
            materials: vec![],
        },
    })
    .await?;
    execute(work::Execute::Submit {
        report: work::Submission::New {
            result: "x".repeat(241),
            verification: "tested".into(),
            materials: materials(),
        },
    })
    .await?;
    let V::Report(saved) = view(e, 2, R::CurrentReport).await? else {
        panic!()
    };
    assert!(saved.current && saved.review.is_none());
    let id = saved.report_id.clone();
    let c = card(e, 2).await?;
    let Some(work::TaskResult::InReview(pointer)) = c.result else {
        panic!()
    };
    assert!(pointer.current);
    assert_eq!(pointer.report_id, id);
    assert_eq!(c.primary_attention, Some(work::Attention::ReviewPending));
    execute(work::Execute::Accept {
        report_id: id.clone(),
        comment: Some("ok".into()),
    })
    .await?;
    e.mutate(
        "edit",
        Command::Knowledge(knowledge::Mutation::Update {
            key: "secret".into(),
            version: 1,
            patch: knowledge::Patch {
                body: Some("new".into()),
                ..Default::default()
            },
            reason: "revision".into(),
        }),
    )
    .await?;
    assert_eq!(card(e, 2).await?.knowledge, ["other", "secret"]);
    let V::Report(full) = view(
        e,
        2,
        R::Report {
            report_id: id.clone(),
        },
    )
    .await?
    else {
        panic!()
    };
    assert_eq!(full.result.len(), 241);
    assert!(matches!(&full.review,Some(work::Review::Accept{comment:Some(note),..}) if note=="ok"));
    let work::SavedMaterial::Knowledge {
        record_id,
        version: 1,
        text_version: 1,
        ..
    } = &full.materials[0]
    else {
        panic!()
    };
    assert!(
        matches!(&saved.materials[0],work::SavedMaterial::Knowledge{record_id:old,..} if old==record_id)
    );
    assert_eq!(e.knowledge_revision("secret", 1).await?.record.body, "old");
    assert!(matches!(
        card(e, 2).await?.result,
        Some(work::TaskResult::Accepted(_))
    ));
    let mut after = None;
    for current in [true, false] {
        let V::Reports(p) = view(
            e,
            2,
            R::Reports {
                cycle_id: None,
                limit: Some(1),
                after,
            },
        )
        .await?
        else {
            panic!()
        };
        assert_eq!(p.items.len(), 1);
        let r = &p.items[0];
        assert_eq!(r.current, current);
        if current {
            assert_eq!(r.summary.len(), 240);
            assert_eq!(r.decision, Some(work::Decision::Accept));
            assert_eq!(r.report_id, id);
        } else {
            assert_eq!(r.summary, "draft");
        }
        after = p.next_cursor;
        assert_eq!(after.is_some(), current);
    }
    change(
        e,
        M::Activity {
            item: 2,
            action: work::Activity::Comment {
                body: "note".into(),
                materials: materials(),
            },
        },
    )
    .await?;
    Ok(())
}

async fn host(core: &Core, scope: &Scope, e: &Engine, pg: bool) -> Result<()> {
    let version = card(e, 3).await?.version;
    assert_eq!(
        e.projected_work(
            vec![plain(3)],
            vec![Default::default(), Default::default()],
            async |_, _| Ok(())
        )
        .await
        .unwrap_err()
        .code(),
        "invalid_projection"
    );
    let missing = e
        .projected_work(
            vec![request(2, history(None))],
            vec![work::Projection {
                event: Some(999),
                ..Default::default()
            }],
            async |_, rows| Ok(rows),
        )
        .await?;
    assert!(matches!(
        missing[0].result,
        Err(RowError::ResourceUnavailable)
    ));
    assert!(card(e, 3).await?.actions.unwrap()[&Action::Start].allowed);
    core.host_transaction(true, async |c| {
        query("UPDATE members SET limited=2 WHERE project=$1 AND actor=$2")
            .bind(scope.project_id())
            .bind(scope.actor_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    let denied = card(e, 3).await?;
    assert_eq!(
        denied.actions.unwrap()[&Action::Start].reasons,
        [Denial::Permission]
    );
    let err = change(
        e,
        M::Execute {
            item: 3,
            expected_version: version,
            action: work::Execute::Start { reason: None },
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "resource_unavailable");
    assert_eq!(card(e, 3).await?.version, version);
    let V::Report(r) = view(e, 2, R::CurrentReport).await? else {
        panic!()
    };
    assert!(matches!(
        r.materials.as_slice(),
        [work::SavedMaterial::Unavailable]
    ));
    let V::Card(c) = view(
        e,
        2,
        R::Card {
            recent_activity: Some(1),
        },
    )
    .await?
    else {
        panic!()
    };
    assert_eq!(c.card.knowledge, ["other"]);
    let event = &c.activity.as_ref().unwrap()[0];
    assert!(
        matches!(&event.details,work::EventDetails::Comment{materials,..} if matches!(materials.as_slice(),[work::ActivityMaterial::Unavailable]))
    );
    let V::Activity(first) = view(e, 2, history(None)).await? else {
        panic!()
    };
    assert_eq!(first.items[0].seq, event.seq);
    let V::Activity(second) = view(e, 2, history(Some(first.next_cursor.unwrap()))).await? else {
        panic!()
    };
    assert_eq!(second.items[0].seq, event.seq - 1);
    let count = e
        .work_get_with(vec![plain(2)], async |conn, rows| {
            let level: i64 =
                query_scalar("SELECT limited FROM members WHERE project=$1 AND actor=$2")
                    .bind(scope.project_id())
                    .bind(scope.actor_id())
                    .fetch_one(conn)
                    .await?;
            let Ok(V::Card(c)) = &rows[0].result else {
                panic!()
            };
            Ok((level, c.card.knowledge.len()))
        })
        .await?;
    assert_eq!(count, (2, 1));
    let seq = e.projected_work(vec![request(2,history(None))],vec![work::Projection{event:Some(event.seq),..Default::default()}],async |_,rows|{
        let Ok(V::Event(ev))=&rows[0].result else{panic!()};
        assert!(matches!(&ev.details,work::EventDetails::Comment{materials,..} if matches!(materials.as_slice(),[work::ActivityMaterial::Unavailable])));
        Ok(ev.seq)
    }).await?;
    assert_eq!(seq, event.seq);
    if pg {
        let first = e
            .projected_work(
                vec![request(2, history(None))],
                vec![work::Projection {
                    events: vec!["created".into()],
                    ..Default::default()
                }],
                async |_, rows| {
                    let Ok(V::Activity(p)) = &rows[0].result else {
                        panic!()
                    };
                    assert!(p.next_cursor.is_none());
                    Ok(p.items[0].seq)
                },
            )
            .await?;
        assert_eq!(first, 1);
        println!("PASS PostgreSQL projected activity filter, only created at seq 1");
    }
    Ok(())
}

pub(super) async fn exercise(core: &Core, pg: bool) -> Result<()> {
    guards::exercise(core, pg).await?;
    let scope = Scope::new(Uuid::new_v4(), Uuid::new_v4());
    provision(core, &scope, "Work").await?;
    let e = core.scope(scope.clone());
    change(
        &e,
        M::Create(work::Create {
            title: "Epic".into(),
            requires_review: Some(true),
            is_epic: true,
            expected_outcome: Some("界".repeat(501)),
            ..Default::default()
        }),
    )
    .await?;
    graph(&e).await?;
    assert!(matches!(
        e.work_get(vec![request(
            1,
            R::Children {
                limit: Some(0),
                after: None
            }
        )])
        .await?[0]
            .result,
        Err(RowError::InvalidLimit)
    ));
    batches(&e).await?;
    evidence(&e).await?;
    host(core, &scope, &e, pg).await?;
    println!(
        "PASS 13 Work selectors, mixed batch, pages, report pins, revoked grants and host projections"
    );
    Ok(())
}
