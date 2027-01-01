//! Public Knowledge API, including a host that changes grants between calls.
use super::*;
use knowledge::{
    Body, DocumentView as View, Mode, Mutation as Change, Outcome, Read, ReadRequest, ReadResult,
    Section, SelectionError, transfer,
};

fn read(key: &str, body: Body) -> Read {
    Read {
        key: key.into(),
        body: Some(body),
        view: None,
        after: None,
        limit: None,
    }
}
fn batch(records: Vec<Read>) -> ReadRequest {
    ReadRequest {
        records: Some(records),
        ..Default::default()
    }
}
async fn one(e: &Engine, req: Read) -> Result<View> {
    let row = e.knowledge_read(batch(vec![req])).await?.into_single()?;
    let Outcome::Found { version, view } = row.outcome else {
        panic!("expected visible document")
    };
    assert_eq!(version, 1);
    Ok(view)
}
async fn add(e: &Engine, key: &str, body: &str, parents: &[&str]) -> Result<()> {
    e.mutate(
        key,
        Command::Knowledge(Change::Create {
            record: knowledge::Record {
                key: key.into(),
                title: format!("Title {key}"),
                body: body.into(),
                summary: Some("Summary".into()),
                tags: vec!["tag".into()],
            },
            parents: parents.iter().map(|k| k.to_string()).collect(),
        }),
    )
    .await?;
    Ok(())
}

async fn pages(e: &Engine) -> Result<()> {
    let text = format!("{}界🚀é\n# A\n## B\n中文\n# C", "я".repeat(32767));
    add(e, "pages", &text, &[]).await?;
    let mut contents = String::new();
    let mut offset = 0;
    loop {
        let View::Text { body } = one(e, read("pages", Body::Text { version: 1, offset })).await?
        else {
            panic!()
        };
        assert_eq!(body.char_offset, offset);
        contents.push_str(&body.content);
        let Some(next) = body.next_char else { break };
        assert_eq!((offset, next), (0, 32768));
        assert!(contents.ends_with('界'));
        offset = next;
    }
    assert_eq!(contents, text);
    assert!(
        knowledge::text_page(&text, text.chars().count())?
            .content
            .is_empty()
    );
    let View::Sections { sections } = one(
        e,
        read(
            "pages",
            Body::Selection {
                version: 1,
                sections: vec![
                    Section::Lines { start: 3, count: 1 },
                    Section::Heading("A".into()),
                ],
            },
        ),
    )
    .await?
    else {
        panic!()
    };
    assert_eq!(sections.len(), 1);
    assert_eq!(
        (
            sections[0].start_line,
            sections[0].end_line,
            sections[0].content.as_str()
        ),
        (2, 4, "# A\n## B\n中文")
    );
    let mut headings = format!("# {}\n", "界".repeat(3000));
    for i in 1..515 {
        headings.push_str(&format!("# T{i}\n"));
    }
    add(e, "outline", &headings, &[]).await?;
    let View::Outline(first) = one(e, read("outline", Body::Mode(Mode::Outline))).await? else {
        panic!()
    };
    assert_eq!(first.next_heading, Some(512));
    assert!(first.headings[0].title_truncated);
    assert_eq!(first.headings[0].title, "界".repeat(2048));
    let View::Outline(last) = one(
        e,
        read(
            "outline",
            Body::Headings {
                version: 1,
                offset: first.next_heading.unwrap(),
            },
        ),
    )
    .await?
    else {
        panic!()
    };
    assert_eq!(last.next_heading, None);
    assert_eq!(first.headings.len() + last.headings.len(), 515);
    for (i, h) in first
        .headings
        .iter()
        .chain(&last.headings)
        .enumerate()
        .skip(1)
    {
        assert_eq!(h.title, format!("T{i}"));
        assert_eq!(h.start_line, i + 1);
        assert!(!h.title_truncated);
    }
    let ReadResult::Batch { records } = e
        .knowledge_read(batch(vec![
            read(
                "pages",
                Body::Text {
                    version: 1,
                    offset: text.chars().count() + 1,
                },
            ),
            read(
                "outline",
                Body::Headings {
                    version: 1,
                    offset: 516,
                },
            ),
        ]))
        .await?
    else {
        panic!()
    };
    assert!(records.iter().all(|row| matches!(
        row.outcome,
        Outcome::Rejected {
            error: SelectionError::InvalidOffset,
            version: 1,
            ..
        }
    )));
    let duplicate = batch(vec![
        read("pages", Body::Mode(Mode::Full)),
        read("pages", Body::Mode(Mode::Version)),
    ]);
    assert_eq!(
        Failure::from(&e.knowledge_read(duplicate).await.unwrap_err()).code,
        "expected_1_to_10_unique_ids"
    );
    println!(
        "PASS text at 32768, sections 2..4, outline 512+3, truncation, invalid offsets and duplicate keys"
    );
    Ok(())
}

async fn visibility(core: &Core, scope: &Scope, e: &Engine) -> Result<()> {
    add(e, "hidden", "secret", &[]).await?;
    add(e, "other", "visible", &[]).await?;
    add(e, "shared", "old", &["other", "hidden"]).await?;
    let tree = e.knowledge_tree().await?;
    assert_eq!(tree.records[2].parents, ["hidden", "other"]);
    let revision = e.knowledge_revision("hidden", 1).await?;
    assert_eq!(revision.record.body, "secret");
    e.mutate("work", task("Task")).await?;
    e.mutate(
        "link",
        Command::Work(work::Mutation::Relation(work::Relation::Add {
            from: work::Source::Work { item: 1 },
            to: work::Target::Knowledge {
                key: "shared".into(),
            },
            kind: work::Kind::References,
        })),
    )
    .await?;
    let relation = |view| Read {
        body: None,
        view: Some(view),
        ..read("shared", Body::Mode(Mode::Metadata))
    };
    let View::References(refs) = one(e, relation(knowledge::View::References)).await? else {
        panic!()
    };
    assert_eq!(refs.items[0].item, 1);
    assert!(!refs.items[0].relation_id.is_empty());
    let cursor = e
        .knowledge_history("shared", Some(1), None)
        .await?
        .next_cursor
        .unwrap();
    let bundle = e.export(None, true).await?;
    core.host_transaction(true, async |c| {
        query("UPDATE members SET limited=1 WHERE project=$1 AND actor=$2")
            .bind(scope.project_id())
            .bind(scope.actor_id())
            .execute(c)
            .await?;
        Ok(())
    })
    .await?;
    let ReadResult::Batch { records } = e
        .knowledge_read(batch(vec![
            read("shared", Body::Mode(Mode::Metadata)),
            read(
                "other",
                Body::Text {
                    version: 2,
                    offset: 0,
                },
            ),
            read(
                "hidden",
                Body::Text {
                    version: 2,
                    offset: 0,
                },
            ),
            read("absent", Body::Mode(Mode::Version)),
        ]))
        .await?
    else {
        panic!()
    };
    assert!(
        records
            .iter()
            .map(|r| r.key.as_str())
            .eq(["shared", "other", "hidden", "absent"])
    );
    let Outcome::Found {
        view: View::Metadata(meta),
        version: 1,
    } = &records[0].outcome
    else {
        panic!()
    };
    assert_eq!(meta.parents, ["other"]);
    assert_eq!(meta.parent_count, 1);
    assert_eq!(
        meta.actions,
        [knowledge::Action::Read, knowledge::Action::Activity]
    );
    assert!(matches!(
        records[1].outcome,
        Outcome::Rejected {
            error: SelectionError::VersionConflict,
            version: 1,
            total_lines: 1
        }
    ));
    assert!(records[2..].iter().all(|r| matches!(
        r.outcome,
        Outcome::Failed {
            error: knowledge::ReadError::ResourceUnavailable
        }
    )));
    let View::Parents(p) = one(e, relation(knowledge::View::Parents)).await? else {
        panic!()
    };
    assert_eq!(
        (p.total, p.items[0].key.as_str(), p.items[0].version),
        (1, "other", 1)
    );
    assert!(matches!(
        one(e, read("other", Body::Mode(Mode::Version))).await?,
        View::Version {}
    ));
    let tree = e.knowledge_tree().await?;
    assert_eq!(tree.records.len(), 2);
    assert_eq!(tree.records[1].parents, ["other"]);
    let ReadResult::Root(roots) = e.knowledge_read(Default::default()).await? else {
        panic!()
    };
    assert_eq!((roots.total, roots.records[0].child_count), (1, 1));
    let ReadResult::Catalog(catalog) = e
        .knowledge_read(ReadRequest {
            view: Some(knowledge::List::Catalog),
            limit: Some(1),
            ..Default::default()
        })
        .await?
    else {
        panic!()
    };
    assert_eq!(catalog.total, 2);
    assert!(catalog.next_cursor.is_some());
    assert_eq!(
        Failure::from(
            &e.knowledge_history("shared", Some(1), Some(&cursor))
                .await
                .unwrap_err()
        )
        .code,
        "invalid_cursor"
    );
    let first = e.knowledge_history("shared", Some(1), None).await?;
    assert!(
        matches!(&first.items[0].action,knowledge::EventAction::Linked(edge) if edge.parent_key=="other" && edge.edge_version==1)
    );
    let last = e
        .knowledge_history("shared", Some(1), Some(&first.next_cursor.unwrap()))
        .await?;
    assert_eq!(last.items[0].action, knowledge::EventAction::Created);
    assert!(last.next_cursor.is_none());
    for err in [
        e.knowledge_revision("hidden", 1).await.unwrap_err(),
        e.archive_preview("hidden", 99).await.unwrap_err(),
        e.archive_preview("absent", 99).await.unwrap_err(),
        e.archive_preview("other", 1).await.unwrap_err(),
    ] {
        assert_eq!(err.code(), "resource_unavailable");
        assert_eq!(err.kind(), fourdt_core::error::Kind::Access);
        assert!(!err.retryable());
        assert_eq!((err.current_version(), err.version_target()), (None, None));
    }
    assert_eq!(
        Failure::from(&e.import_preview(&bundle, None).await.unwrap_err()).code,
        "permission_denied"
    );
    println!(
        "PASS mixed batch, filtered DAG, references, revoked revision, filtered history and denied plans"
    );
    Ok(())
}

async fn transfer_plan(src: &Engine, dst: &Engine) -> Result<()> {
    use transfer::{AllowedAction, ChangedField, ConflictKind, Resolution};
    add(src, "parent", "same", &[]).await?;
    add(src, "child", "new", &["parent"]).await?;
    add(src, "conflict", "incoming", &[]).await?;
    add(dst, "parent", "same", &[]).await?;
    add(dst, "conflict", "original", &[]).await?;
    let bundle = src.export(None, true).await?;
    for gzip in [false, true] {
        let bytes = bundle.encode(gzip)?;
        let decoded = transfer::Bundle::decode(bytes.as_slice())?;
        assert_eq!(decoded.records(), bundle.records());
        assert_eq!(decoded.links()[0].parent_key, "parent");
        assert_eq!(decoded.links()[0].child_key, "child");
    }
    let plan = dst.import_preview(&bundle, None).await?;
    assert_eq!((plan.records, plan.links), (3, 1));
    assert_eq!(plan.creates, ["child"]);
    assert_eq!(plan.unchanged, ["parent"]);
    let [conflict] = plan.conflicts.as_slice() else {
        panic!()
    };
    assert_eq!(conflict.kind, ConflictKind::SameLocation);
    assert_eq!(conflict.existing_version, 1);
    assert_eq!(conflict.changed_fields, [ChangedField::Body]);
    assert_eq!(conflict.suggested_key, "conflict-2");
    assert!(conflict.allowed_actions.contains(&AllowedAction::Overwrite));
    assert_eq!(dst.knowledge_tree().await?.records.len(), 2);
    let apply = |bundle, plan_hash, resolutions| {
        Command::Knowledge(Change::Import(Box::new(transfer::Import {
            bundle,
            parent: None,
            plan_hash,
            resolutions,
        })))
    };
    let bytes = bundle.encode(false)?;
    let import = || -> Result<Command> {
        Ok(apply(
            transfer::Bundle::decode(bytes.as_slice())?,
            plan.plan_hash.clone(),
            [(conflict.source_key.clone(), Resolution::Overwrite)].into(),
        ))
    };
    let first = dst.mutate("apply", import()?).await?;
    let replay = dst.mutate("apply", import()?).await?;
    assert!(!first.replayed && replay.replayed && first.outcome == replay.outcome);
    let MutationOutcome::Knowledge(fourdt_core::KnowledgeChange::Import(i)) = first.outcome else {
        panic!()
    };
    assert_eq!(
        (
            i.created,
            i.updated,
            i.unchanged,
            i.skipped,
            i.links_created
        ),
        (1, 1, 1, 0, 1)
    );
    assert_eq!(i.keys["child"], "child");
    let old = dst.knowledge_revision("conflict", 1).await?;
    assert_eq!(
        (
            old.record.body.as_str(),
            old.record.title.as_str(),
            old.record.summary.as_deref()
        ),
        ("original", "Title conflict", Some("Summary"))
    );
    let bundle = dst.export(None, true).await?;
    let next = dst.import_preview(&bundle, None).await?;
    assert_eq!(next.unchanged, ["child", "conflict", "parent"]);
    dst.mutate("repeat", apply(bundle, next.plan_hash, Default::default()))
        .await?;
    let history = dst.knowledge_history("conflict", None, None).await?;
    assert_eq!(history.items.len(), 2);
    assert_eq!(history.items[0].version, 2);
    assert_eq!(
        dst.knowledge_revision("conflict", 2).await?.record.body,
        "incoming"
    );
    println!(
        "PASS JSON/gzip, import create/unchanged/conflict, overwrite, unchanged repeat and original revision"
    );
    Ok(())
}

async fn archive(e: &Engine) -> Result<()> {
    e.mutate(
        "pin",
        Command::UpdateProject {
            version: 1,
            reason: "pin".into(),
            patch: ProjectPatch {
                important_knowledge: Some(vec![fourdt_core::ImportantKnowledge {
                    key: "parent".into(),
                    position: 0,
                }]),
                ..Default::default()
            },
        },
    )
    .await?;
    let plan = e.archive_preview("parent", 1).await?;
    assert_eq!(plan.project_version, Some(2));
    assert_eq!(plan.removed_pins, ["parent"]);
    assert_eq!(plan.records.len(), 2);
    assert_eq!(plan.links, [("parent".into(), "child".into(), 1)]);
    let cut = |confirm| {
        Command::Knowledge(Change::Archive {
            key: "parent".into(),
            version: 1,
            token: plan.token.clone(),
            confirm,
        })
    };
    for (confirm, code) in [
        (None, "cascade_confirmation_required"),
        (Some(false), "archive_declined"),
    ] {
        assert_eq!(
            Failure::from(&e.mutate("cut", cut(confirm)).await.unwrap_err()).code,
            code
        );
        assert_eq!(e.archive_preview("parent", 1).await?, plan);
        assert_eq!(e.archive_list(None, None).await?.total, 0);
    }
    e.mutate("cut", cut(Some(true))).await?;
    let archived = e.archive_list(None, None).await?;
    assert_eq!(archived.total, 2);
    assert_eq!(archived.records[0].key, "child");
    assert_eq!(e.project().await?.version, 3);
    assert_eq!(
        Failure::from(&e.knowledge_revision("parent", 2).await.unwrap_err()).code,
        "resource_unavailable"
    );
    assert_eq!(e.knowledge_revision("parent", 1).await?.record.body, "same");
    println!(
        "PASS archive links, pins, refused and confirmed cascade, transition without text revision"
    );
    Ok(())
}

pub(super) async fn exercise(core: &Core) -> Result<()> {
    let project = || Scope::new(Uuid::new_v4(), Uuid::new_v4());
    let (a, b, c) = (project(), project(), project());
    for s in [&a, &b, &c] {
        provision(core, s, "Knowledge").await?;
    }
    visibility(core, &a, &core.scope(a.clone())).await?;
    let src = core.scope(b);
    let dst = core.scope(c);
    transfer_plan(&src, &dst).await?;
    archive(&dst).await?;
    pages(&src).await
}
