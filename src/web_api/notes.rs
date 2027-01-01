use super::*;
use knowledge::{
    Mutation as K,
    transfer::{Bundle, Import},
};
fn multipart_error(e: axum::extract::multipart::MultipartError) -> crate::Error {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        crate::Error::from_code("request_too_large")
    } else {
        crate::Error::from_code("invalid_form")
    }
}

/// Handle a multipart import or preview after authentication. Pass the Knowledge-relative path segments.
pub async fn import(p: &impl Host, tail: &[&str], req: Request) -> Result<Response> {
    let (parent, preview) = match tail {
        ["import", "preview"] => (None, true),
        [k, "import", "preview"] => (Some(*k), true),
        ["import"] => (None, false),
        [k, "import"] => (Some(*k), false),
        _ => bail!("resource_unavailable"),
    };
    let mut form = axum::extract::Multipart::from_request(req, &())
        .await
        .map_err(|_| crate::Error::from_code("unsupported_media_type"))?;
    let mut file = None;
    let mut v = json!({});
    while let Some(field) = form.next_field().await.map_err(multipart_error)? {
        let name = field
            .name()
            .ok_or_else(|| crate::Error::from_code("invalid_form"))?
            .to_owned();
        let bytes = field.bytes().await.map_err(multipart_error)?;
        match name.as_str() {
            "file" if file.is_none() => file = Some(bytes),
            "planHash" | "clientMutationId" | "resolutions"
                if !preview && v.get(&name).is_none() =>
            {
                ensure!(bytes.len() < 1024 * 1024, "request_too_large");
                v[&name] = json!(
                    std::str::from_utf8(&bytes)
                        .map_err(|_| crate::Error::from_code("invalid_request"))?
                )
            }
            _ => bail!("invalid_form"),
        }
    }
    let file = file.ok_or_else(|| crate::Error::from_code("missing_file"))?;
    ensure!(file.len() <= 10 * 1024 * 1024, "bundle_too_large");
    let bundle = tokio::task::spawn_blocking(move || Bundle::decode(&file[..]))
        .await
        .map_err(|_| crate::Error::host())??;
    if preview {
        return Ok(Json(p.engine().import_preview(&bundle, parent).await?).into_response());
    }
    let mut resolutions = BTreeMap::new();
    let rows = crate::input::json(v["resolutions"].as_str().unwrap_or("[]").as_bytes())?;
    for mut row in serde_json::from_value::<Vec<Value>>(rows)
        .map_err(|_| crate::Error::from_code("invalid_form"))?
    {
        let key = get(&row, "sourceKey")?.to_string();
        ensure!(crate::valid_key(&key), "invalid_key");
        row.as_object_mut().unwrap().remove("sourceKey");
        ensure!(
            resolutions.insert(key, parse(row)?).is_none(),
            "duplicate_resolution"
        );
    }
    let import = Import {
        bundle,
        resolutions,
        parent: parent.map(String::from),
        plan_hash: get(&v, "planHash")?.into(),
    };
    command(p, &v, Command::Knowledge(K::Import(Box::new(import)))).await
}
pub(super) async fn route(p: &impl Host, m: &str, tail: &[&str], mut v: Value) -> Result<Response> {
    let engine = p.engine();
    use contracts::*;
    let value = match (m, tail) {
        ("GET", []) => {
            fields(&v, &["limit", "after", "view"])?;
            json!(engine.knowledge_read(parse(v)?).await?)
        }
        ("GET", [k]) if v["view"] == "graph" => {
            fields(&v, &["view"])?;
            p.graph(k).await?
        }
        ("GET", [k]) => {
            if v.get("startLine").is_some() || v.get("lineCount").is_some() {
                let start = num(&v, "startLine")?;
                let count = num(&v, "lineCount")?;
                ensure!(
                    (1..=9_007_199_254_740_991).contains(&start)
                        && (1..=1000).contains(&count)
                        && v.as_object().unwrap().len() == 2,
                    "invalid_range"
                );
                let row = engine
                    .knowledge_read(parse(json!({"records":[{"key":k,"body":"full"}]}))?)
                    .await?
                    .into_single()?;
                let crate::knowledge::Outcome::Found {
                    version,
                    view: crate::knowledge::DocumentView::Full { body },
                } = row.outcome
                else {
                    bail!("resource_unavailable")
                };
                let body = body.content;
                let lines: Vec<_> = body
                    .split('\n')
                    .skip((start - 1) as usize)
                    .take(count as usize)
                    .collect();
                return Ok(Json(json!({"key":k,"version":version,"body":{"startLine":start,"endLine":start+lines.len() as i64-1,"content":lines.join("\n")}})).into_response());
            }
            let mut req = v;
            inject(&mut req, "key", json!(k))?;
            if let Some(body) = req["body"].as_str().filter(|b| b.starts_with('{')) {
                req["body"] = crate::input::json(body.as_bytes())?;
            }
            let r = json!(
                p.engine()
                    .knowledge_read(parse(json!({"records":[req]}))?)
                    .await?
                    .into_single()?
            );
            if let Some(err) = r["error"].as_str() {
                if err == "version_conflict"
                    && let Some(version) = r["version"].as_i64()
                {
                    return Err(crate::Error::conflict(
                        version,
                        crate::error::VersionTarget::Document,
                    ));
                }
                bail!(err)
            }
            r
        }
        ("POST", ["export"] | [_, "export"]) => {
            fields(&v, &["representation", "includeDescendants"])?;
            let descendants = v
                .get("includeDescendants")
                .map(|x| {
                    x.as_bool()
                        .ok_or_else(|| crate::Error::from_code("invalid_input"))
                })
                .transpose()?
                .unwrap_or(true);
            ensure!(tail.len() == 2 || descendants, "invalid_input");
            let gzip = match v
                .get("representation")
                .map(|x| {
                    x.as_str()
                        .ok_or_else(|| crate::Error::from_code("invalid_representation"))
                })
                .transpose()?
                .unwrap_or("json_gzip")
            {
                "json_gzip" => true,
                "json" => false,
                _ => bail!("invalid_representation"),
            };
            let root = (tail.len() == 2).then(|| tail[0].to_string());
            let name = root.as_deref().unwrap_or("root");
            let filename = format!(
                r#"attachment; filename="knowledge-{name}.json{}""#,
                if gzip { ".gz" } else { "" }
            );
            let bundle = engine.export(root, descendants).await?;
            let bytes = tokio::task::spawn_blocking(move || bundle.encode(gzip))
                .await
                .map_err(|_| crate::Error::host())??;
            let mime = if gzip {
                "application/gzip"
            } else {
                "application/json; charset=utf-8"
            };
            return Ok((
                [
                    (header::CONTENT_TYPE, mime),
                    (header::CONTENT_DISPOSITION, filename.as_str()),
                ],
                bytes,
            )
                .into_response());
        }
        _ => {
            let prepared = match (m, tail) {
                ("POST", []) => parse::<NewNote>(v)?.prepare(),
                ("PATCH", [key]) => {
                    inject(&mut v, "key", json!(key))?;
                    parse::<Edit>(v)?.prepare()?
                }
                ("POST", [key, op @ ("link" | "unlink")]) => {
                    inject(&mut v, "key", json!(key))?;
                    inject(
                        &mut v,
                        "action",
                        json!(if *op == "link" { "add" } else { "remove" }),
                    )?;
                    parse::<Edge>(v)?.prepare()
                }
                ("POST", [key, "activity"]) => {
                    inject(&mut v, "key", json!(key))?;
                    parse::<History>(v)?.prepare(&engine).await?
                }
                ("POST", ["archive"]) => parse::<Archive>(v)?.prepare(&engine).await?,
                _ => bail!("resource_unavailable"),
            };
            match prepared {
                Prepared::Read(data) => json!(data),
                Prepared::Write(id, cmd) => p.commit(&id, Command::Knowledge(cmd)).await?,
            }
        }
    };
    Ok(Json(value).into_response())
}
