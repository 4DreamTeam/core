use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use fourdt_core::Result;
use fourdt_core::input::parse;
use fourdt_core::{Command, Database, Engine, maintenance, work};

use fourdt_core::web_api::{self, failure, fields, get, query_params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use uuid::Uuid;
mod preferences;
include!("routes.rs");
static FILES: &[(&str, &[u8], &str)] = include!(concat!(env!("OUT_DIR"), "/ui.rs"));
struct Local {
    engine: Engine,
    db: Database,
    host: String,
    auth: String,
    requests: Arc<tokio::sync::Semaphore>,
    tickets: tokio::sync::Mutex<BTreeMap<String, std::time::Instant>>,
    build: String,
    backup: tokio::sync::Mutex<Option<PathBuf>>,
}
impl Local {
    async fn storage(&self, op: &str) -> Result<Value> {
        let mut last = self.backup.lock().await;
        match op {
            "doctor" => Ok(json!(maintenance::doctor(self.db.clone()).await?)),
            "backup" => {
                let file = PathBuf::from(format!("backup-{}.4dt", Uuid::new_v4()));
                let mut r = json!(maintenance::backup(self.db.clone(), &file).await?);
                r["file"] = json!(file);
                *last = Some(file);
                Ok(r)
            }
            "verify" => Ok(json!(
                maintenance::verify(
                    last.as_ref()
                        .ok_or_else(|| fourdt_core::Error::from_code("missing_backup"))?
                )
                .await?
            )),
            "restore" => {
                let file = PathBuf::from(format!("restored-{}.sqlite", Uuid::new_v4()));
                let mut r = json!(
                    maintenance::restore(
                        Database::Sqlite(file.clone()),
                        last.as_ref()
                            .ok_or_else(|| fourdt_core::Error::from_code("missing_backup"))?,
                    )
                    .await?
                );
                r["file"] = json!(file);
                Ok(r)
            }
            _ => bail!("resource_unavailable"),
        }
    }
}
pub async fn serve(db: Database) -> Result<()> {
    let engine = Engine::open(db.clone()).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let host = listener.local_addr()?.to_string();
    let token = Uuid::new_v4();
    let build = hex::encode(Sha256::digest(
        FILES.iter().find(|x| x.0 == "/index.html").unwrap().1,
    ));
    println!("http://{host}/projects/local#token={token}");
    let state = Local {
        host,
        db,
        engine,
        build,
        requests: Arc::new(tokio::sync::Semaphore::new(32)),
        tickets: Default::default(),
        auth: format!("Bearer {token}"),
        backup: Default::default(),
    };
    axum::serve(
        listener,
        Router::new()
            .fallback(handler)
            .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024))
            .with_state(Arc::new(state)),
    )
    .await?;
    Ok(())
}
async fn handler(State(s): State<Arc<Local>>, req: Request) -> Response {
    let mut r = respond(&s, req).await.unwrap_or_else(failure);
    let h = r.headers_mut();
    h.insert("x-4dt-build", s.build.parse().unwrap());
    h.insert("cache-control", "no-store".parse().unwrap());
    h.insert("referrer-policy", "no-referrer".parse().unwrap());
    h.insert("x-content-type-options", "nosniff".parse().unwrap());
    h.insert("content-security-policy","default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'".parse().unwrap());
    r
}
async fn respond(s: &Arc<Local>, req: Request) -> Result<Response> {
    let h = req.headers();
    let origin = format!("http://{}", s.host);
    let m = req.method().clone();
    if h.get("host").is_none_or(|x| x != s.host.as_str())
        || h.get("origin").is_some_and(|x| x != origin.as_str())
        || h.get("sec-fetch-site")
            .is_some_and(|x| x != "same-origin" && x != "none")
    {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    let path = req.uri().path().to_owned();
    let parts = path
        .strip_prefix('/')
        .ok_or_else(|| fourdt_core::Error::from_code("invalid_path"))?
        .split('/')
        .collect::<Vec<_>>();
    if let ["api", "v1", "projects", "local", tail @ ..] = parts.as_slice() {
        let redeem = m == "POST" && tail == ["tabs", "redeem"];
        ensure!(
            redeem || h.get("authorization").is_some_and(|x| x == s.auth.as_str()),
            "permission_denied"
        );
        ensure!(m == "GET" || h.contains_key("origin"), "origin_denied");
        if h.get("x-4dt-build").is_some_and(|x| x != s.build.as_str())
            || (m != "GET" && !h.contains_key("x-4dt-build"))
        {
            bail!("stale_client");
        }
        ensure!(m == "GET" || req.uri().query().is_none(), "invalid_query");
        ensure!(
            h.get_all("content-type").iter().count() <= 1,
            "unsupported_media_type"
        );
        if let ["knowledge", rest @ ..] = tail
            && m == "POST"
            && matches!(
                rest,
                ["import"] | [_, "import"] | ["import", "preview"] | [_, "import", "preview"]
            )
        {
            return web_api::import(s.as_ref(), rest, req).await;
        }
        let v = if m == "GET" {
            let v = query_params(req.uri().query().unwrap_or_default())?;
            ensure!(
                axum::body::to_bytes(req.into_body(), 0).await.is_ok(),
                "invalid_input"
            );
            v
        } else {
            let mime = h
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            let mut parts = mime.split(';').map(str::trim);
            ensure!(
                parts
                    .next()
                    .is_some_and(|v| v.eq_ignore_ascii_case("application/json"))
                    && parts
                        .next()
                        .is_none_or(|v| v.eq_ignore_ascii_case("charset=utf-8"))
                    && parts.next().is_none(),
                "unsupported_media_type"
            );
            let bytes = axum::body::to_bytes(req.into_body(), 12 * 1024 * 1024)
                .await
                .map_err(|_| fourdt_core::Error::from_code("request_too_large"))?;
            let v = fourdt_core::input::json(&bytes)?;
            ensure!(v.is_object(), "invalid_input");
            v
        };
        if redeem {
            fields(&v, &["ticket"])?;
            let ticket = get(&v, "ticket")?;
            let issued = s.tickets.lock().await.remove(ticket);
            ensure!(
                issued.is_some_and(|t| t.elapsed().as_secs() < 10),
                "permission_denied"
            );
            return Ok(Json(json!({"token":s.auth.trim_start_matches("Bearer ")})).into_response());
        }
        if m == "POST" && tail == ["tabs"] {
            fields(&v, &[])?;
            let mut live = s.tickets.lock().await;
            live.retain(|_, t| t.elapsed().as_secs() < 10);
            ensure!(live.len() < 128, "rate_limited");
            let ticket = Uuid::new_v4().to_string();
            live.insert(ticket.clone(), std::time::Instant::now());
            return Ok(Json(json!({"ticket":ticket})).into_response());
        }
        // Dropping a request during BEGIN can leave SQLite's single connection
        // inside a transaction. Only admit authenticated, fully parsed requests,
        // then let each transaction finish even after the tab navigates away.
        let permit = s
            .requests
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| fourdt_core::Error::host())?;
        let state = s.clone();
        let length = tail.len();
        return tokio::spawn(async move {
            let _permit = permit;
            let parts: Vec<_> = path.split('/').collect();
            dispatch(&state, m.as_str(), &parts[parts.len() - length..], v).await
        })
        .await
        .map_err(|_| fourdt_core::Error::host())?;
    }
    ensure!(m == "GET", "method_not_allowed");
    if path == "/" {
        return Ok(Redirect::temporary("/projects/local").into_response());
    }
    let resource = match parts.as_slice() {
        ["projects", "local"]
        | [
            "projects",
            "local",
            "work" | "knowledge" | "settings" | "context" | "activity" | "search",
        ]
        | ["projects", "local", "knowledge" | "work", _]
        | ["projects", "local", "knowledge", _, "edit"] => "/index.html",
        _ => &path,
    };
    let &(_, bytes, mime) = FILES
        .iter()
        .find(|x| x.0 == resource)
        .ok_or_else(|| fourdt_core::Error::from_code("resource_unavailable"))?;
    Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}
async fn counts(p: &Engine) -> Result<Value> {
    p.project_read_with(async |c, project, _, _| {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT status,count(*) FROM tasks WHERE project_id=$1 AND archived=0 GROUP BY status",
        )
        .bind(project.project_id())
        .fetch_all(c)
        .await?;
        Ok(json!({"work":{"counts":rows.into_iter().collect::<BTreeMap<_,_>>()}}))
    })
    .await
}
async fn summary(p: &Engine) -> Result<Value> {
    p.resume_with(async |c, context| {
        let pinned = &context.project.important_knowledge;
        let recent: Vec<_> = context
            .knowledge
            .iter()
            .filter(|doc| !pinned.iter().any(|pin| pin.key == doc.key))
            .take(5)
            .collect();
        let attention: Vec<_> = context
            .work
            .iter()
            .filter(|task| !task.attention_reasons.is_empty())
            .collect();
        let id = &context.project.project_id;
        let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT item,title,status,snapshot FROM tasks WHERE project_id=$1 AND archived=0
             AND status NOT IN ('done','cancelled') ORDER BY last_activity DESC,item DESC LIMIT 10",
        )
        .bind(id)
        .fetch_all(&mut *c)
        .await?;
        let mut active = Vec::new();
        for (item, title, status, raw) in rows {
            let task: Value = serde_json::from_str(&raw)?;
            active.push(
                json!({"item":item,"title":title,"status":status,"priority":task["priority"]}),
            );
        }
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM tasks WHERE project_id=$1 AND archived=0 AND attention<5",
        )
        .bind(id)
        .fetch_one(c)
        .await?;
        Ok(json!({
            "project": context.project,
            "work": {"active": active, "counts": context.work_summary},
            "attention": {"items": attention, "total": total},
            "knowledge": {"important": pinned, "recent": recent}
        }))
    })
    .await
}
async fn neighborhood(p: &Engine, key: &str) -> Result<Value> {
    p.project_read_with(async |c,project,_,_|{
 let rows:Vec<(String,String,String,i64,String,i64,i64)>=sqlx::query_as(
 "WITH nodes AS (
 SELECT 'current' AS kind,CAST($2 AS TEXT) AS doc_key
 UNION ALL SELECT 'parents',parent FROM knowledge_edges WHERE project_id=$1 AND child=$2 AND active=1
 UNION ALL SELECT 'children',child FROM knowledge_edges WHERE project_id=$1 AND parent=$2 AND active=1)
 SELECT kind,k.doc_key,k.title,k.version,coalesce(k.summary,''),k.updated_ms,
 (SELECT count(*) FROM knowledge_edges e WHERE e.project_id=$1 AND e.parent=k.doc_key AND active=1)
 FROM nodes JOIN knowledge k USING(doc_key) WHERE k.project_id=$1 AND archived=0 ORDER BY title,k.doc_key")
 .bind(project.project_id()).bind(key).fetch_all(c).await?;
 let mut data=json!({"parents":[],"children":[]});
 for(kind,key,title,version,summary,updated,count)in rows{
 let item=json!({"key":key,"title":title,"version":version,"summary":summary,"updatedAtMs":updated,"childCount":count});
 if kind=="current"{data["current"]=item}else{data[kind].as_array_mut().ok_or_else(|| fourdt_core::Error::from_code("invalid_graph"))?.push(item)}
 }
 ensure!(data.get("current").is_some(),"resource_unavailable");Ok(data)
 }).await
}
async fn activity(p: &Engine, v: &Value) -> Result<Value> {
    fields(v, &["limit", "after"])?;
    let limit = v
        .get("limit")
        .map(|x| {
            x.as_i64()
                .ok_or_else(|| fourdt_core::Error::from_code("invalid_limit"))
        })
        .transpose()?
        .unwrap_or(50);
    ensure!((1..=50).contains(&limit), "invalid_limit");
    let (before, tie) = match v["after"].as_str() {
        Some(a) => {
            let (t, k) = a
                .split_once(':')
                .ok_or_else(|| fourdt_core::Error::from_code("invalid_cursor"))?;
            (
                t.parse::<i64>()
                    .map_err(|_| fourdt_core::Error::from_code("invalid_request"))?,
                k,
            )
        }
        None => (i64::MAX, ""),
    };
    p.project_read_with(async |c,project,_,_|{
 type Event=(i64,String,String,Option<String>,Option<i64>,Option<String>,i64,String);
 let rows:Vec<Event>=sqlx::query_as("WITH events AS (
 SELECT a.at_us,'w:'||a.item||':'||a.seq AS tie,'work' AS kind,t.title,a.item,CAST(NULL AS TEXT) AS doc_key,a.task_version AS version,a.event AS action
 FROM activity a JOIN tasks t USING(project_id,item) WHERE a.project_id=$1 AND t.archived=0
 UNION ALL SELECT e.at_us,'k:'||e.doc_key||':'||e.seq,'knowledge',k.title,NULL,e.doc_key,e.version,e.action FROM knowledge_events e JOIN knowledge k USING(project_id,doc_key) WHERE e.project_id=$1 AND k.archived=0
 UNION ALL SELECT changed_at_ms*1000,'p:'||version,'project',NULL,NULL,NULL,version,origin FROM project_revisions WHERE project_id=$1)
 SELECT * FROM events WHERE (at_us,tie)<($2,$3) ORDER BY at_us DESC,tie DESC LIMIT $4")
 .bind(project.project_id()).bind(before).bind(tie).bind(limit+1).fetch_all(c).await?;
 let more=rows.len()>limit as usize;
 let mut items=vec![];let mut cursor=String::new();
 for(at,tie,kind,title,item,key,version,action) in rows.into_iter().take(limit as usize){
 cursor=format!("{at}:{tie}");
 let action=if kind=="work"{serde_json::from_str::<Value>(&action)?["event"].take()}else{json!(action)};
 items.push(json!({"atMs":at/1000,"type":kind,"title":title,"item":item,"key":key,"version":version,"action":action}));
 }
 Ok(json!({"items":items,"nextCursor":more.then_some(cursor)}))
 }).await
}
