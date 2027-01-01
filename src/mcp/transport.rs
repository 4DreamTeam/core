//! rmcp normally decodes arguments into a map before handler dispatch.
//! Inspect raw tool arguments first, keeping protocol errors outside tools.
use super::*;
use rmcp::{
    model::RequestMetaObject,
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::Transport,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::io::{self, Write};
use tokio::io::{AsyncBufReadExt, BufReader, Lines, Stdin};

pub struct Stdio {
    lines: Lines<BufReader<Stdin>>,
    tools: Vec<Tool>,
}
impl Stdio {
    pub fn new() -> Self {
        Self {
            lines: BufReader::new(tokio::io::stdin()).lines(),
            tools: Server::tools(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    jsonrpc: String,
    #[serde(borrow, default, deserialize_with = "present")]
    id: Option<&'a RawValue>,
    method: String,
    params: Option<&'a RawValue>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call<'a> {
    name: String,
    #[serde(borrow, default, deserialize_with = "present")]
    arguments: Option<&'a RawValue>,
    #[serde(rename = "_meta")]
    metadata: Option<&'a RawValue>,
}
// Omission is valid for a notification ID or optional arguments. Explicit null is invalid.
fn present<'de: 'a, 'a, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<&'a RawValue>, D::Error> {
    <&RawValue>::deserialize(d).map(Some)
}

fn protocol(id: &Value, code: i32) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":match code{
        -32700=>"Parse error",-32601=>"Method not found. Use MCP 2026-07-28 and server/discover",-32602=>"Invalid params",_=>"Invalid request"
    }}})
}
// Check metadata even on the early error path, where no SDK handler runs.
fn validate_meta(id: &Value, value: Value) -> std::result::Result<(), Value> {
    let meta: RequestMetaObject =
        serde_json::from_value(value).map_err(|_| protocol(id, -32602))?;
    let version = meta
        .protocol_version()
        .ok_or_else(|| protocol(id, -32602))?;
    if !VERSIONS.contains(&version) {
        let error = ErrorData::unsupported_protocol_version(version, VERSIONS);
        return Err(json!({"jsonrpc":"2.0", "id":id, "error":error}));
    }
    if !meta.missing_required_keys(&version).is_empty() {
        return Err(protocol(id, -32602));
    }
    Ok(())
}

impl Stdio {
    fn decode(
        &self,
        line: &str,
    ) -> std::result::Result<Option<RxJsonRpcMessage<RoleServer>>, Value> {
        // Validate syntax without constructing a dictionary.
        serde_json::from_str::<&RawValue>(line).map_err(|_| protocol(&Value::Null, -32700))?;
        let rpc: Envelope =
            serde_json::from_str(line).map_err(|_| protocol(&Value::Null, -32600))?;
        let id = rpc
            .id
            .and_then(|r| serde_json::from_str::<Value>(r.get()).ok())
            .unwrap_or_default();
        if rpc.jsonrpc != "2.0" || (rpc.id.is_some() && !(id.is_i64() || id.is_string())) {
            return Err(protocol(&Value::Null, -32600));
        }
        if rpc.id.is_none() {
            // Notifications never get a response. Only cancellation is relevant here.
            if rpc.method == "notifications/cancelled" && input::json(line.as_bytes()).is_ok() {
                return Ok(serde_json::from_str(line).ok());
            }
            return Ok(None);
        }
        let invalid = || protocol(&id, -32602);
        match rpc.method.as_str() {
            "tools/call" => {
                let call: Call = rpc
                    .params
                    .and_then(|p| serde_json::from_str(p.get()).ok())
                    .ok_or_else(invalid)?;
                let meta = call
                    .metadata
                    .and_then(|r| input::json(r.get().as_bytes()).ok())
                    .ok_or_else(invalid)?;
                validate_meta(&id, meta)?;
                if !self.tools.iter().any(|t| t.name == call.name) {
                    return Err(invalid());
                }
                if call
                    .arguments
                    .is_some_and(|r| !input::json(r.get().as_bytes()).is_ok_and(|v| v.is_object()))
                {
                    let result = error(Failure::from(&fourdt_core::Error::from_code(
                        "invalid_input",
                    )));
                    return Err(json!({"jsonrpc":"2.0","id":id,"result":result}));
                }
            }
            "server/discover" | "tools/list" => {
                let mut params = rpc
                    .params
                    .and_then(|p| input::json(p.get().as_bytes()).ok())
                    .ok_or_else(invalid)?;
                let fields = params.as_object_mut().ok_or_else(invalid)?;
                validate_meta(&id, fields.remove("_meta").ok_or_else(invalid)?)?;
                if !fields.is_empty() {
                    // The complete catalog fits on one page, so no cursor is valid.
                    return Err(invalid());
                }
            }
            _ => return Err(protocol(&id, -32601)),
        }
        serde_json::from_str(line).map(Some).map_err(|_| invalid())
    }
}
async fn emit(value: impl Serialize + Send + 'static) -> io::Result<()> {
    tokio::task::spawn_blocking(move || {
        let mut out = io::stdout().lock();
        serde_json::to_writer(&mut out, &value)?;
        out.write_all(b"\n")?;
        out.flush()
    })
    .await?
}
impl Transport<RoleServer> for Stdio {
    type Error = io::Error;
    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        emit(item)
    }
    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        while let Ok(Some(line)) = self.lines.next_line().await {
            match self.decode(&line) {
                Ok(Some(r)) => return Some(r),
                Ok(None) => continue,
                Err(e) => emit(e).await.ok()?,
            }
        }
        None
    }
    async fn close(&mut self) -> io::Result<()> {
        Ok(())
    }
}
