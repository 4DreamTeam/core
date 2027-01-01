use super::*;
use work::Mutation as W;

async fn first_card(p: &impl Host, request: work::Request) -> Result<Value> {
    let result = p
        .cards(vec![request])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| crate::Error::from_code("resource_unavailable"))?;
    if let Some(e) = result["error"].as_str() {
        bail!(e)
    }
    Ok(result)
}
fn number(raw: &str) -> Result<i64> {
    let n = raw
        .parse::<i64>()
        .map_err(|_| crate::Error::from_code("invalid_item"))?;
    ensure!(n > 0 && n.to_string() == raw, "invalid_item");
    Ok(n)
}

pub(super) async fn route(p: &impl Host, m: &str, tail: &[&str], mut v: Value) -> Result<Response> {
    use contracts::*;
    if let ["work", n, ..] = tail {
        inject(&mut v, "item", json!(number(n)?))?;
    }
    let (id, cmd) = match (m, tail) {
        ("GET", ["work"]) => {
            return Ok(Json(p.engine().work_find(parse(v)?).await?).into_response());
        }
        ("GET", ["work", _]) => return Ok(Json(first_card(p, parse(v)?).await?).into_response()),
        ("POST", ["work"]) => {
            let a: NewTask = parse(v)?;
            (a.client_mutation_id, W::Create(a.task))
        }
        ("POST", ["work", _, "activity"]) => parse::<Activity>(v)?.command(),
        ("POST", ["work", _, "execute"]) => {
            let a: Execute = parse(v)?;
            (
                a.client_mutation_id,
                W::Execute {
                    item: a.item,
                    expected_version: a.expected_version,
                    action: a.action,
                },
            )
        }
        ("POST", ["work", _, "blocker"]) => {
            let a: Blocker = parse(v)?;
            (
                a.client_mutation_id,
                W::Blocker {
                    item: a.item,
                    expected_version: a.expected_version,
                    action: a.action,
                },
            )
        }
        ("POST", ["work", _, "archive"]) => {
            let a: TaskArchive = parse(v)?;
            (
                a.client_mutation_id,
                W::Archive {
                    item: a.item,
                    expected_version: a.expected_version,
                    action: a.action,
                },
            )
        }
        ("PATCH", ["work", _])
        | ("POST", ["work", _, "move" | "epic-move" | "dependency-update"]) => {
            let kind = match tail.get(2) {
                Some(&"move") => "move",
                Some(&"epic-move") => "epic_move",
                Some(_) => "dependency",
                None => {
                    let patch = v
                        .as_object_mut()
                        .unwrap()
                        .remove("patch")
                        .ok_or_else(|| crate::Error::from_code("invalid_input"))?;
                    inject(&mut v, "action", json!({"patch":patch}))?;
                    "update"
                }
            };
            inject(&mut v["action"], "type", json!(kind))?;
            let a: Plan = parse(v)?;
            (
                a.client_mutation_id,
                W::Plan {
                    item: a.item,
                    expected_version: a.expected_version,
                    action: a.action,
                },
            )
        }
        ("POST", ["relations"]) => {
            let a: Relation = parse(v)?;
            (a.client_mutation_id, W::Relation(a.action))
        }
        ("POST", ["relations", "find"]) => {
            fields(&v, &["entity", "limit", "after"])?;
            let entity = v
                .as_object_mut()
                .unwrap()
                .remove("entity")
                .ok_or_else(|| crate::Error::from_code("invalid_input"))?;
            let result = match get(&entity, "type")? {
                "work" => {
                    fields(&entity, &["type", "item"])?;
                    v["type"] = json!("references");
                    first_card(p, parse(json!({"item":entity["item"],"read":v}))?).await?
                }
                "knowledge" => {
                    fields(&entity, &["type", "key"])?;
                    v["key"] = entity["key"].clone();
                    v["view"] = json!("references");
                    let row = json!(
                        p.engine()
                            .knowledge_read(parse(json!({"records":[v]}))?)
                            .await?
                            .into_single()?
                    );
                    if let Some(e) = row["error"].as_str() {
                        bail!(e)
                    }
                    row
                }
                _ => bail!("invalid_input"),
            };
            return Ok(Json(result).into_response());
        }
        _ => bail!("resource_unavailable"),
    };
    Ok(Json(p.commit(&id, Command::Work(cmd)).await?).into_response())
}
