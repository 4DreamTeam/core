//! HTTP v1. Hosts supply a scoped engine, policy-aware projections and the
//! write boundary. No credentials, global project lookup or installation state.
use crate::Result;
use crate::input::parse;
use crate::{Command, Engine, contracts, error::Failure, knowledge, work};
use axum::{
    Json,
    extract::{FromRequest, Request},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
mod notes;
mod tasks;
pub use notes::import;

/// Trusted, authenticated request boundary (feature `web-api`).
/// Return Core errors unchanged from every method. Convert private host
/// failures with [crate::Error::host]. The outer HTTP handler maps errors
/// with [failure]. Protocol framing and authentication belong to the host.
pub trait Host: Sync {
    /// Engine scoped to this actor and project.
    fn engine(&self) -> Engine;
    /// Authorized task projections, retaining per-row refusals.
    fn cards(&self, items: Vec<work::Request>) -> impl Future<Output = Result<Vec<Value>>> + Send;
    /// Visible neighbors only.
    fn graph(&self, key: &str) -> impl Future<Output = Result<Value>> + Send;
    /// Apply one command using the supplied ID and the host's journal.
    fn commit(&self, id: &str, cmd: Command) -> impl Future<Output = Result<Value>> + Send;
}

/// Extract clientMutationId from the request and dispatch through the authenticated host journal.
pub async fn command(p: &impl Host, v: &Value, cmd: Command) -> Result<Response> {
    Ok(Json(p.commit(get(v, "clientMutationId")?, cmd).await?).into_response())
}
/// Render a whole-call error at the HTTP boundary. Use `.await.unwrap_or_else(failure)`.
pub fn failure(error: crate::Error) -> Response {
    let f = Failure::from(&error);
    use crate::error::Kind;
    let status = match f.code.as_str() {
        "invalid_session" => 401,
        "reauth_required" | "permission_denied" | "origin_denied" | "domain_denied" => 403,
        "resource_unavailable" | "invalid_invitation" => 404,
        "method_not_allowed" => 405,
        "unsupported_media_type" => 415,
        "bundle_too_large" | "request_too_large" => 413,
        "rate_limited" => 429,
        _ => match f.kind {
            Kind::Conflict => 409,
            Kind::Storage => 500,
            Kind::Temporary => 503,
            Kind::Access => 403,
            _ => 400,
        },
    };

    (
        StatusCode::from_u16(status).unwrap(),
        Json(json!({"error":f})),
    )
        .into_response()
}
/// Require a string field or return invalid_input.
pub fn get<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .ok_or_else(|| crate::Error::from_code("invalid_input"))
}
/// Require a signed 64-bit integer field or return invalid_input.
pub fn num(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64()
        .ok_or_else(|| crate::Error::from_code("invalid_input"))
}
/// Reject non-objects and unknown keys. Check required values separately.
pub fn fields(v: &Value, allowed: &[&str]) -> Result<()> {
    ensure!(
        v.as_object()
            .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str()))),
        "invalid_input"
    );
    Ok(())
}
fn inject(v: &mut Value, name: &str, value: Value) -> Result<()> {
    ensure!(v.is_object() && v.get(name).is_none(), "invalid_input");
    v[name] = value;
    Ok(())
}
/// Decode the query without a leading question mark and reject duplicate names.
pub fn query_params(s: &str) -> Result<Value> {
    let mut v = json!({});
    for (k, value) in url::form_urlencoded::parse(s.as_bytes()) {
        ensure!(v.get(k.as_ref()).is_none(), "duplicate_parameter");
        v[k.as_ref()] = match k.as_ref() {
            "read" | "statuses" | "priorities" | "labels" | "parent" | "archived" | "limit"
            | "schedule" | "before" | "version" | "startLine" | "lineCount" => {
                crate::input::json(value.as_bytes())
                    .map_err(|_| crate::Error::from_code("invalid_query"))?
            }
            "assigneeUserId" if value == "null" => Value::Null,
            _ => json!(value),
        };
    }
    Ok(v)
}

/// Dispatch an authenticated HTTP v1 method, path segments and parsed input. Map errors with [failure].
pub async fn route(p: &impl Host, m: &str, tail: &[&str], mut v: Value) -> Result<Response> {
    ensure!(v.is_object(), "invalid_input");
    let out = match (m, tail) {
        ("GET", []) => {
            fields(&v, &[])?;
            json!(p.engine().project().await?)
        }
        ("GET", ["history"]) => {
            fields(&v, &["before"])?;
            json!(
                p.engine()
                    .project_history(v.get("before").cloned().map(parse).transpose()?)
                    .await?
            )
        }
        ("GET", ["revision"]) => {
            fields(&v, &["version"])?;
            json!(p.engine().project_revision(num(&v, "version")?).await?)
        }
        (_, ["work" | "relations", ..]) => return tasks::route(p, m, tail, v).await,
        (_, ["knowledge", parts @ ..]) => return notes::route(p, m, parts, v).await,
        ("PATCH", []) => {
            let x: contracts::UpdateProject = parse(v.clone())?;
            return command(
                p,
                &v,
                Command::UpdateProject {
                    version: x.expected_version,
                    patch: x.patch,
                    reason: x.reason,
                },
            )
            .await;
        }
        ("POST", ["restore", "preview"]) => {
            let x: contracts::PreviewRestore = parse(v)?;
            json!(
                p.engine()
                    .project_restore_preview(x.expected_version, x.source_version)
                    .await?
            )
        }
        ("POST", ["restore"]) => {
            let x: contracts::RestoreProject = parse(v.clone())?;
            return command(
                p,
                &v,
                Command::RestoreProject {
                    version: x.expected_version,
                    source: x.source_version,
                    reason: x.reason,
                    token: x.token,
                    return_archived: x.return_archived,
                },
            )
            .await;
        }
        ("GET", ["search"]) => {
            ensure!(v.get("query").is_none(), "invalid_query");
            v["query"] = v
                .as_object_mut()
                .unwrap()
                .remove("q")
                .ok_or_else(|| crate::Error::from_code("invalid_query"))?;
            return Ok(Json(p.engine().search(parse(v)?).await?).into_response());
        }
        _ => bail!("resource_unavailable"),
    };

    Ok(Json(out).into_response())
}
