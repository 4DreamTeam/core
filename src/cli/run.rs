//! Adapt terminal arguments to the same requests used by the other hosts.
use super::{
    catalog::Op::*,
    database,
    parse::{Request, bytes, reader, string},
};
use fourdt_core::{
    Command, Engine, contracts as c,
    input::parse,
    knowledge::{self as k, transfer},
    maintenance, work as w,
};
use fourdt_core::{Error, Result};
use serde_json::{Value, json};
use std::path::Path;

fn single(row: Value) -> Result<Value> {
    if let Some(code) = row["error"].as_str() {
        bail!(code);
    }
    Ok(row)
}
fn take_reason(v: &mut Value) -> String {
    v.as_object_mut()
        .unwrap()
        .remove("reason")
        .and_then(|s| s.as_str().map(str::to_owned))
        .unwrap_or_default()
}
async fn search(app: &Engine, mut fields: Value) -> Result<Value> {
    if fields.get("scope").is_some() {
        return Ok(json!(app.search(parse(fields)?).await?));
    }
    let mut results = json!({});
    let mut cursors = vec![];
    for scope in ["knowledge", "work"] {
        let after = fields
            .as_object_mut()
            .unwrap()
            .remove(&format!("{scope}After"));
        cursors.push((scope, after));
    }
    for (scope, after) in cursors {
        let mut scoped = fields.clone();
        scoped["scope"] = json!(scope);
        if let Some(cursor) = after {
            scoped["after"] = cursor
        }
        results[scope] = json!(app.search(parse(scoped)?).await?);
    }
    Ok(results)
}

impl Request<'_> {
    pub async fn run(&mut self) -> Result<Option<Value>> {
        let m = self.args;
        let op = self.spec.op;
        let f = self.fields.take();
        let path = || Path::new(string(m, "file").unwrap());
        if op == Verify {
            return Ok(Some(json!(maintenance::verify(path()).await?)));
        }
        if op == Init {
            let app = database::init(
                m,
                f["name"].as_str().unwrap(),
                f["brief"].as_str().unwrap_or(""),
            )
            .await?;
            return Ok(Some(json!(app.resume().await?.project)));
        }
        let db = database::select(m, op)?;
        let data = match op {
            Trust => json!({"trusted":true}),
            Status => {
                let backend = match &db {
                    fourdt_core::Database::Sqlite(_) => "sqlite",
                    fourdt_core::Database::Postgres(_) => "postgres",
                };
                let summary = Engine::open(db).await?.resume().await?;
                json!({"backend":backend,"snapshotFormat":fourdt_core::SNAPSHOT_FORMAT,"project":summary.project,"workSummary":summary.work_summary})
            }
            Doctor => json!(maintenance::doctor(db).await?),
            Reindex => json!(maintenance::reindex(db).await?),
            Backup => json!(maintenance::backup(db, path()).await?),
            Recover => json!(maintenance::restore(db, path()).await?),
            Mcp => {
                rmcp::service::serve_directly(
                    crate::mcp::Server::new(Engine::open(db).await?),
                    crate::mcp::Stdio::new(),
                    None,
                )
                .waiting()
                .await
                .map_err(|_| Error::host())?;
                return Ok(None);
            }
            #[cfg(feature = "web")]
            Web => {
                crate::web::serve(db).await?;
                return Ok(None);
            }
            _ => {
                let app = Engine::open(db).await?;
                self.application(&app, f).await?
            }
        };
        Ok(Some(data))
    }
    async fn application(&self, app: &Engine, mut f: Value) -> Result<Value> {
        let op = self.spec.op;
        let m = self.args;
        let id = || self.id.as_deref().unwrap();
        let version = || *m.get_one::<i64>("expected-version").unwrap();
        let item = || m.get_one::<i64>("item").copied().expect("item argument");
        let mut envelope = json!({});
        if self.spec.version {
            envelope["expectedVersion"] = json!(version())
        }
        if self.spec.mutation {
            envelope["clientMutationId"] = json!(id())
        }
        let command = match op {
            Resume => return Ok(json!(app.resume().await?)),
            Project => {
                return match f["version"].as_i64() {
                    Some(v) => Ok(json!(app.project_revision(v).await?)),
                    None => Ok(json!(app.project().await?)),
                };
            }
            History => return Ok(json!(app.project_history(f["before"].as_i64()).await?)),
            Preview => {
                return Ok(json!(
                    app.project_restore_preview(version(), f["sourceVersion"].as_i64().unwrap())
                        .await?
                ));
            }
            Restore => Command::RestoreProject {
                version: version(),
                source: f["sourceVersion"].as_i64().unwrap(),
                token: f["token"].as_str().unwrap().into(),
                return_archived: f["returnArchived"] == true,
                reason: take_reason(&mut f),
            },
            Update => Command::UpdateProject {
                version: version(),
                reason: take_reason(&mut f),
                patch: parse(f)?,
            },
            Search => return search(app, f).await,
            Read | List => return app.knowledge_read(parse(f)?).await.map(|data| json!(data)),
            Tree => return app.knowledge_tree().await.map(|data| json!(data)),
            Get(view) => {
                f[if matches!(view, "full" | "outline") {
                    "body"
                } else {
                    "view"
                }] = json!(view);
                let data = app.knowledge_read(parse(json!({"records":[f]}))?).await?;
                return single(json!(data.into_single()?));
            }
            Create | Edit | Edge(_) | Archive(_) | Revision(_) => {
                if op == Edit {
                    let key = f.as_object_mut().unwrap().remove("key").unwrap();
                    f = json!({"key":key,"reason":take_reason(&mut f),"patch":f});
                }
                f.as_object_mut()
                    .unwrap()
                    .append(envelope.as_object_mut().unwrap());
                if let Edge(tag) | Archive(tag) | Revision(tag) = op {
                    f["action"] = json!(tag)
                }
                let request = match op {
                    Create => parse::<c::NewNote>(f)?.prepare(),
                    Edit => parse::<c::Edit>(f)?.prepare()?,
                    Edge(_) => parse::<c::Edge>(f)?.prepare(),
                    Archive(_) => parse::<c::Archive>(f)?.prepare(app).await?,
                    Revision(_) => parse::<c::History>(f)?.prepare(app).await?,
                    _ => unreachable!(),
                };
                match request {
                    c::Prepared::Read(data) => return Ok(json!(data)),
                    c::Prepared::Write(_, cmd) => Command::Knowledge(cmd),
                }
            }
            Export => {
                let bundle = app
                    .export(f["root"].as_str().map(String::from), f["single"] != true)
                    .await?;
                let data = bundle.encode(f["gzip"] == true)?;
                database::new_file(Path::new(string(m, "file").unwrap()), &data)?;
                return Ok(json!({"bytes":data.len()}));
            }
            Import(apply) => {
                let bundle = transfer::Bundle::decode(reader(string(m, "file").unwrap())?)?;
                let parent = f["parent"].as_str().map(String::from);
                if !apply {
                    return app
                        .import_preview(&bundle, parent.as_deref())
                        .await
                        .map(|data| json!(data));
                }
                let resolutions = string(m, "resolutions")
                    .map(|path| transfer::resolutions(&bytes(path)?))
                    .transpose()?
                    .unwrap_or_default();
                Command::Knowledge(k::Mutation::Import(Box::new(transfer::Import {
                    bundle,
                    parent,
                    plan_hash: f["planHash"].as_str().unwrap().into(),
                    resolutions,
                })))
            }
            Find => return app.work_find(parse(f)?).await.map(|list| json!(list)),
            Card => {
                f["type"] = json!("card");
                let row = parse(json!({"item":item(),"read":f}))?;
                return single(json!(app.local_tasks(vec![row]).await?.remove(0)));
            }
            Tasks => {
                return Ok(json!({"items":app.local_tasks(parse::<c::GetTasks>(f)?.items).await?}));
            }
            Task => Command::Work(w::Mutation::Create(parse(f)?)),
            Link => Command::Work(w::Mutation::Relation(w::Relation::Add {
                from: w::Source::Work { item: item() },
                to: w::Target::Knowledge {
                    key: f["key"].as_str().unwrap().into(),
                },
                kind: w::Kind::References,
            })),
            Unlink => Command::Work(w::Mutation::Relation(w::Relation::Remove {
                relation_id: f["relationId"].as_str().unwrap().into(),
            })),
            Plan(_) | Execute(_) | Submit(_) | Activity(_) | Obstacle(_) | Blocker(_)
            | TaskArchive(_) => {
                use w::Mutation as W;
                Command::Work(match op {
                    Plan(tag) => {
                        if tag == "update" {
                            f = json!({"patch":f})
                        }
                        f["type"] = json!(tag);
                        W::Plan {
                            item: item(),
                            expected_version: version(),
                            action: parse(f)?,
                        }
                    }
                    Execute(tag) => {
                        if tag == "report" {
                            f = json!({"report":f})
                        }
                        f["type"] = json!(tag);
                        W::Execute {
                            item: item(),
                            expected_version: version(),
                            action: parse(f)?,
                        }
                    }
                    Submit(tag) => {
                        f["type"] = json!(tag);
                        W::Execute {
                            item: item(),
                            expected_version: version(),
                            action: w::Execute::Submit { report: parse(f)? },
                        }
                    }
                    Activity(tag) => {
                        f["type"] = json!(tag);
                        envelope["item"] = json!(item());
                        envelope["action"] = f;
                        parse::<c::Activity>(envelope)?.command().1
                    }
                    Obstacle(tag) => {
                        let previous = f.as_object_mut().unwrap().remove("previousBlockerId");
                        f["type"] = json!(tag);
                        W::Blocker {
                            item: item(),
                            expected_version: version(),
                            action: w::Blocker::Create {
                                blocker: parse(f)?,
                                previous_blocker_id: previous.map(parse).transpose()?,
                            },
                        }
                    }
                    Blocker(tag) => {
                        f["type"] = json!(tag);
                        W::Blocker {
                            item: item(),
                            expected_version: version(),
                            action: parse(f)?,
                        }
                    }
                    TaskArchive(tag) => W::Archive {
                        item: item(),
                        expected_version: version(),
                        action: parse(json!(tag))?,
                    },
                    _ => unreachable!(),
                })
            }
            _ => unreachable!(),
        };
        app.mutate(id(), command).await.map(|r| json!(r))
    }
}
