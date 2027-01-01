mod catalog;
mod database;
mod parse;
mod run;

use fourdt_core::error::{Failure, VersionTarget};
use fourdt_core::{Error, Result};
use serde_json::{Value, json};
use std::io::{self, Write};

#[derive(Clone, Copy)]
enum Layout {
    Plain,
    WorkRead,
    WorkRows,
    WorkRow,
    Card,
}

fn text(out: &mut String, value: &Value, depth: usize, layout: Layout) {
    let indent = "  ".repeat(depth);
    match value {
        Value::Object(map) if !map.is_empty() => {
            // Put the card before optional events and its identity before actions.
            let first: &[&str] = match layout {
                Layout::WorkRow if map.contains_key("card") => &["item", "card"],
                Layout::Card => &["item", "title", "status", "version"],
                _ => &[],
            };
            let header = first.iter().filter_map(|&key| map.get_key_value(key));
            let rest = map.iter().filter(|(key, _)| !first.contains(&key.as_str()));
            for (key, v) in header.chain(rest) {
                out.push_str(&indent);
                out.push_str(key);
                out.push_str(if v.is_object() || v.is_array() {
                    "\n"
                } else {
                    "  "
                });
                let child = match (layout, key.as_str()) {
                    (Layout::WorkRead, "items") => Layout::WorkRows,
                    (Layout::WorkRow, "card") => Layout::Card,
                    _ => Layout::Plain,
                };
                text(out, v, depth + 1, child)
            }
        }
        Value::Array(items) if !items.is_empty() => {
            let child = match layout {
                Layout::WorkRows => Layout::WorkRow,
                _ => Layout::Plain,
            };
            for v in items {
                out.push_str(&indent);
                out.push_str(if v.is_object() { "-\n" } else { "- " });
                text(out, v, depth + 1, child)
            }
        }
        _ => {
            if let Some(s) = value.as_str() {
                for ch in s.chars() {
                    if ch == '\n' {
                        out.push('\n');
                        out.push_str(&indent)
                    } else if ch.is_control() {
                        out.extend(ch.escape_default())
                    } else {
                        out.push(ch)
                    }
                }
            } else {
                if value.is_array() || value.is_object() {
                    out.push_str(&indent)
                }
                out.push_str(&value.to_string())
            }
            out.push('\n');
        }
    }
}
fn show_schema(data: Value, json: bool) -> Result<()> {
    if json {
        return print(data, true, false, Layout::Plain);
    }
    let commands = data["commands"].as_array().unwrap();
    let mut out = io::stdout().lock();
    if commands.len() == 1 {
        writeln!(out, "{}", serde_json::to_string_pretty(&data)?)?;
    } else {
        for c in commands {
            writeln!(
                out,
                "{:<30} {}",
                c["path"].as_str().unwrap(),
                c["description"].as_str().unwrap()
            )?;
        }
        writeln!(
            out,
            "Run 4dt schema COMMAND for details or add --json for the full catalog."
        )?;
    }
    Ok(())
}

// Core hints use the stdio action names. Adapt only the generated card
// field, never user-authored content or recorded events.
fn local_hints(card: &mut Value) {
    if let Some(step) = card.get_mut("nextStep")
        && let Some(hint) = step.as_str()
    {
        *step = json!(hint.replace("work_execute ", "4dt work ").replace(
            "use work_blocker to resolve it by blockerId",
            "use 4dt work blocker resolve with --blocker-id"
        ));
    }
}

fn print(value: Value, json: bool, markdown: bool, layout: Layout) -> Result<()> {
    let mut out = io::stdout().lock();
    if markdown {
        let body = value["body"]["content"]
            .as_str()
            .or_else(|| value["record"]["body"].as_str())
            .ok_or_else(|| fourdt_core::Error::from_code("invalid_body"))?;
        out.write_all(body.as_bytes())?;
    } else if json {
        writeln!(out, "{value}")?
    } else {
        let mut result = String::new();
        text(&mut result, &value, 0, layout);
        out.write_all(result.as_bytes())?
    }
    out.flush()?;
    Ok(())
}
fn conflict_hint(target: Option<VersionTarget>, version: Option<i64>) -> Option<String> {
    let (name, read) = match target? {
        VersionTarget::Project => ("project", "Read the project again"),
        VersionTarget::Document => ("document", "Read the Knowledge document again"),
        VersionTarget::Edge => (
            "edge",
            "Check whether the parent-child link exists and read its version",
        ),
        VersionTarget::Task => ("task", "Read the task card or plan again"),
        VersionTarget::Order => (
            "order",
            "Refresh sibling order in both source and destination groups",
        ),
        VersionTarget::EpicOrder => ("epic_order", "Refresh the project-wide epic order"),
    };
    Some(format!(
        "{name}, current version {}. {read} and reconcile changes. Use a new mutation ID for a changed request.",
        version?
    ))
}

fn fail(err: Error, json: bool, status: u8, id: Option<&str>) -> u8 {
    let mut error = json!(Failure::from(&err));
    let hint = match err.code() {
        "invalid_activity_limit" => fourdt_core::work::RowError::InvalidActivityLimit.hint(),
        "project_not_found" => {
            Some("Run 4dt project init --name NAME or select --sqlite PATH or --postgres.")
        }
        "untrusted_project" => Some(
            "Check the nearest .4dt/config.toml. Use an explicit database or project trust with the verified selection.",
        ),
        "invalid_config" => {
            Some("Check .4dt/config.toml or select --sqlite PATH or --postgres explicitly.")
        }
        _ if status == 2 => Some("Check --help or 4dt schema for this command."),
        _ => None,
    };
    if let Some(hint) = hint {
        error["hint"] = json!(hint)
    }
    if let Some(id) = id {
        error["mutationId"] = json!(id)
    }
    if json {
        eprintln!("{}", json!({"error":error}))
    } else {
        let conflict = conflict_hint(err.version_target(), err.current_version());
        eprintln!(
            "4dt: {} {}",
            err.code(),
            conflict.as_deref().or(hint).unwrap_or("")
        );
        if let Some(id) = id {
            eprintln!("Mutation ID {id:?}")
        }
    }
    status
}

pub async fn main() -> u8 {
    let specs = catalog::catalog();
    let raw: Vec<_> = std::env::args_os().collect();
    // clap propagates global flags between levels, keeping only the last
    // value. Check multiplicity before resolving any project or reading stdin.
    let options: Vec<_> = raw
        .iter()
        .take_while(|v| *v != "--")
        .filter_map(|v| v.to_str())
        .map(|v| v.split('=').next().unwrap())
        .collect();
    let json = options.contains(&"--json");
    if ["--sqlite", "--postgres", "--json"]
        .iter()
        .any(|flag| options.iter().filter(|v| *v == flag).count() > 1)
        || (options.contains(&"--postgres") && options.contains(&"--sqlite"))
    {
        return fail(Error::from_code("invalid_input"), json, 2, None);
    }
    let matches = match parse::command(&specs).try_get_matches_from(&raw) {
        Ok(m) => m,
        Err(e) if !e.use_stderr() => {
            if json {
                let result = if e.kind() == clap::error::ErrorKind::DisplayVersion {
                    json!({"version":env!("CARGO_PKG_VERSION")})
                } else {
                    json!({"help":e.to_string()})
                };
                return print(result, true, false, Layout::Plain).map_or(1, |_| 0);
            }
            let _ = e.print();
            return 0;
        }
        Err(e) => {
            if json {
                return fail(Error::from_code("invalid_input"), true, 2, None);
            }
            let _ = e.print();
            return 2;
        }
    };
    if let Some(m) = matches.subcommand_matches("schema") {
        return match parse::describe(&specs, m) {
            Ok(v) => show_schema(v, json).map_or_else(|e| fail(e, json, 1, None), |_| 0),
            Err(e) => fail(e, json, 2, None),
        };
    }
    let mut args = &matches;
    let mut parts = vec![];
    while let Some((name, sub)) = args.subcommand() {
        parts.push(name);
        args = sub
    }
    let path = parts.join(" ");
    let spec = specs.iter().find(|s| s.path == path).unwrap();
    let mut req = match parse::Request::parse(spec, args) {
        Ok(req) => req,
        Err(e) => {
            let status = if e.kind() == fourdt_core::error::Kind::Storage {
                1
            } else {
                2
            };
            return fail(e, json, status, None);
        }
    };
    let result = req.run().await.and_then(|value| {
        if let Some(mut data) = value {
            let layout = match spec.op {
                catalog::Op::Card => {
                    local_hints(&mut data["card"]);
                    Layout::WorkRow
                }
                catalog::Op::Tasks => {
                    if let Some(rows) = data["items"].as_array_mut() {
                        for row in rows {
                            if let Some(card) = row.get_mut("card") {
                                local_hints(card)
                            }
                        }
                    }
                    Layout::WorkRead
                }
                _ => Layout::Plain,
            };
            if let Some(id) = &req.id {
                data["mutationId"] = json!(id)
            }
            print(
                data,
                json,
                spec.markdown && args.get_flag("markdown"),
                layout,
            )?;
        }
        Ok(())
    });
    match result {
        Ok(()) => 0,
        Err(e) => {
            let usage = e.code() == "invalid_input";
            fail(e, json, if usage { 2 } else { 1 }, req.id.as_deref())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_guidance_requires_a_disclosed_counter() {
        use VersionTarget::*;
        for (target, name, subject) in [
            (Project, "project", "project again"),
            (Document, "document", "Knowledge document"),
            (Edge, "edge", "parent-child link"),
            (Task, "task", "task card"),
            (Order, "order", "source and destination"),
            (EpicOrder, "epic_order", "project-wide epic order"),
        ] {
            let hint = conflict_hint(Some(target), Some(0)).unwrap();
            assert!(hint.starts_with(&format!("{name}, current version 0.")));
            assert!(hint.contains(subject));
        }
        assert_eq!(conflict_hint(None, None), None);
        assert_eq!(conflict_hint(Some(Task), None), None);
        assert_eq!(conflict_hint(None, Some(1)), None);
    }
}
