//! Offsets are valid only within the same project, actor, grants and query generations.
use crate::Result;
use crate::{ExecutionContext, Tx, checksum::digest, knowledge::Access};
use schemars::Schema;
use serde::Serialize;
use sqlx::query_scalar;

const DEFAULT_LIMIT: usize = 20;
const MIN_LIMIT: usize = 1;
const MAX_LIMIT: usize = 50;
const WORK_MAX_LIMIT: usize = 100;

// Describe the same bounds used below. Keep validation in the page reader
// so an invalid selector can fail independently of the rest of a batch.
fn describe_limit(schema: &mut Schema, max: usize) {
    schema.insert("minimum".into(), MIN_LIMIT.into());
    schema.insert("maximum".into(), max.into());
    schema.insert("default".into(), DEFAULT_LIMIT.into());
}

pub(crate) fn limit_schema(schema: &mut Schema) {
    describe_limit(schema, MAX_LIMIT);
}

pub(crate) fn work_limit_schema(schema: &mut Schema) {
    describe_limit(schema, WORK_MAX_LIMIT);
}

pub(crate) async fn page(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    access: &Access,
    query_id: impl Serialize,
    after: Option<&str>,
    limit: Option<usize>,
) -> Result<(usize, usize, String)> {
    page_with_limit(tx, scope, access, query_id, after, limit, MAX_LIMIT).await
}
pub(crate) async fn work_page(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    access: &Access,
    query_id: impl Serialize,
    after: Option<&str>,
    limit: Option<usize>,
) -> Result<(usize, usize, String)> {
    page_with_limit(tx, scope, access, query_id, after, limit, WORK_MAX_LIMIT).await
}
async fn page_with_limit(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    access: &Access,
    query_id: impl Serialize,
    after: Option<&str>,
    limit: Option<usize>,
    max: usize,
) -> Result<(usize, usize, String)> {
    let p = scope.project_id();
    let generation: i64 = query_scalar("SELECT generation FROM projects WHERE project_id=$1")
        .bind(p)
        .fetch_one(&mut **tx)
        .await?;
    let tag = digest(&(
        "cursor/2",
        p,
        scope.actor_id(),
        generation,
        access,
        query_id,
    ))?;
    let n = limit.unwrap_or(DEFAULT_LIMIT);
    ensure!((MIN_LIMIT..=max).contains(&n), "invalid_limit");
    let start = if let Some(cursor) = after {
        let (raw, hash) = cursor
            .strip_prefix("v2.")
            .ok_or_else(|| crate::Error::from_code("invalid_cursor"))?
            .split_once('.')
            .ok_or_else(|| crate::Error::from_code("invalid_cursor"))?;
        ensure!(digest(&(&tag, raw))? == hash, "invalid_cursor");
        raw.parse::<usize>()
            .ok()
            .filter(|&n| n < i64::MAX as usize)
            .ok_or(())
            .map_err(|_| crate::Error::from_code("invalid_cursor"))?
    } else {
        0
    };
    Ok((start, n, tag))
}
pub(crate) fn next(tag: &str, end: usize, total: usize) -> Result<Option<String>> {
    if end >= total {
        return Ok(None);
    }
    Ok(Some(format!(
        "v2.{end}.{}",
        digest(&(tag, end.to_string()))?
    )))
}

/// An ordered page from a cursor-based read in any feature profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    /// Visible items in result order.
    pub items: Vec<T>,
    /// Opaque continuation for the same request, absent at the end.
    pub next_cursor: Option<String>,
}
