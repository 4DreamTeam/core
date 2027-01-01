use super::catalog::{Op, Spec, schema};
use clap::{Arg, ArgAction, ArgMatches, Command};
use fourdt_core::Result;
use fourdt_core::{input, knowledge::transfer::Resolution};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, io::Read};

fn flag(key: &str) -> String {
    let mut name = String::new();
    for ch in key.chars() {
        if ch.is_ascii_uppercase() {
            name.push('-')
        }
        name.push(ch.to_ascii_lowercase())
    }
    name
}
fn option(name: &str, help: &str, switch: bool) -> Arg {
    Arg::new(name.to_owned())
        .long(name.to_owned())
        .help(help.to_owned())
        .action(if switch {
            ArgAction::SetTrue
        } else {
            ArgAction::Set
        })
}
fn string_field(s: &Value) -> bool {
    s["type"] == "string"
        || s["type"]
            .as_array()
            .is_some_and(|a| a.contains(&json!("string")))
        || s["anyOf"]
            .as_array()
            .is_some_and(|a| a.iter().any(string_field))
}

impl Spec {
    fn has_input(&self) -> bool {
        !self.payload["properties"].as_object().unwrap().is_empty()
    }
    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(name.to_owned()).about(self.about);
        if let Some(key) = self.position {
            let mut arg = Arg::new(key).required(true);
            if key == "item" {
                arg = arg.value_parser(clap::value_parser!(i64))
            }
            cmd = cmd.arg(arg)
        }
        if self.mutation {
            cmd = cmd.arg(option(
                "mutation-id",
                "Stable ID for exact retries (otherwise generated)",
                false,
            ))
        }
        if self.version {
            cmd = cmd.arg(
                option("expected-version", "Required current version", false)
                    .required(true)
                    .value_parser(clap::value_parser!(i64)),
            )
        }
        if self.markdown {
            cmd = cmd.arg(option("markdown", "Raw complete document body", true))
        }
        if self.uses_path() {
            cmd = cmd.arg(option("file", "File path", false).required(true))
        }
        if let Some(text) = self.text {
            cmd = cmd.arg(
                option("file", &format!("UTF-8 {text} from path or -"), false)
                    .conflicts_with(flag(text)),
            )
        }
        if self.op == Op::Import(true) {
            cmd = cmd.arg(option(
                "resolutions",
                "Conflict decisions from JSON path or -",
                false,
            ))
        }
        if self.has_input() {
            cmd = cmd.arg(option(
                "input",
                "JSON fields from path or - (no overlap with flags)",
                false,
            ));
        }
        // Help and schema share this order even with serde_json/preserve_order.
        let properties = self.payload["properties"].as_object().unwrap();
        for (key, s) in properties.iter().collect::<BTreeMap<_, _>>() {
            let required = self.payload["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == key);
            let switch = self.switch(key);
            let kind = if string_field(s) {
                "TEXT"
            } else if s["type"] == "integer" {
                "INT"
            } else if s["type"] == "boolean" {
                "true|false"
            } else {
                "JSON"
            };
            let choices = s.get("enum").map(|a| format!(" {a}")).unwrap_or_default();
            let help = format!(
                "{key}{choices}{}",
                if required { " (required)" } else { "" }
            );
            let mut arg = option(&flag(key), &help, switch);
            if required {
                let mut alternatives = vec!["input"];
                if self.text == Some(key) {
                    alternatives.push("file")
                }
                arg = arg.required_unless_present_any(alternatives);
            }
            if !switch {
                arg = arg.value_name(kind)
            }
            cmd = cmd.arg(arg)
        }
        cmd
    }
    fn describe(&self) -> Value {
        let cmd = self.command(self.path);
        let mut args = vec![];
        for a in cmd.get_arguments() {
            let id = a.get_id().as_str();
            let key = self.payload["properties"]
                .as_object()
                .unwrap()
                .keys()
                .find(|k| flag(k) == id);
            let ty = match id {
                "expected-version" | "item" => "integer",
                "file" | "input" | "resolutions" => "path",
                _ if !a.get_action().takes_values() => "switch",
                _ => "string",
            };
            let mut arg = json!({"name":a.get_long().map_or_else(||id.to_string(),|n|format!("--{n}")),
                "positional":a.get_long().is_none(),"required":a.is_required_set(),"type":ty});
            if let Some(k) = key {
                arg["field"] = json!(k);
                arg["required"] = json!(
                    self.payload["required"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v == k)
                );
                if ty != "switch" {
                    arg["type"] = json!(if string_field(&self.payload["properties"][k]) {
                        "string"
                    } else {
                        "json"
                    })
                }
            }
            if let Some(h) = a.get_help() {
                arg["help"] = json!(h.to_string())
            }
            args.push(arg)
        }
        let mut formats = if self.stream {
            vec!["stream"]
        } else {
            vec!["text", "json"]
        };
        if self.markdown {
            formats.push("markdown")
        }
        let mut data = json!({"path":self.path,"description":self.about,"arguments":args,"formats":formats,
            "database":self.destination(),"fileField":self.text,
            "input":self.has_input().then_some(&self.payload)});
        if self.op == Op::Search {
            data["input"]["dependentRequired"] = json!({"after":["scope"]});
            data["input"]["not"] = json!({"required":["scope"],"anyOf":[{"required":["knowledgeAfter"]},{"required":["workAfter"]}]});
        }
        if self.op == Op::Export {
            data["input"]["if"] =
                json!({"required":["single"],"properties":{"single":{"const":true}}});
            data["input"]["then"] = json!({"required":["root"]});
        }
        if self.op == Op::Import(true) {
            data["resolutions"] = schema::<BTreeMap<String, Resolution>>()
        }
        data
    }
}

fn tree(mut cmd: Command, prefix: &str, specs: &[Spec]) -> Command {
    let mut children = std::collections::BTreeSet::new();
    for spec in specs {
        if let Some(rest) = spec.path.strip_prefix(prefix) {
            let name = rest.split_whitespace().next().unwrap();
            if !children.insert(name) {
                continue;
            }
            let child = if name == rest {
                spec.command(name)
            } else {
                let group = format!("{prefix}{name}");
                tree(
                    Command::new(name.to_owned()).about(super::catalog::group_about(&group)),
                    &format!("{group} "),
                    specs,
                )
            };
            cmd = cmd.subcommand(child)
        }
    }
    cmd.subcommand_required(true).disable_help_subcommand(true)
}
pub fn command(specs: &[Spec]) -> Command {
    let cmd = Command::new("4dt")
        .version(env!("CARGO_PKG_VERSION"))
        .about("4DreamTeam Core · local owner CLI")
        .color(clap::ColorChoice::Never)
        .arg(
            option("sqlite", "Select a trusted SQLite path", false)
                .global(true)
                .conflicts_with("postgres"),
        )
        .arg(option("postgres", "Use FOURDT_POSTGRES_URL", true).global(true))
        .arg(option("json", "Machine-readable output", true).global(true))
        .subcommand(
            Command::new("schema")
                .about("List commands or inspect one command without a project")
                .arg(Arg::new("path").num_args(0..)),
        );
    tree(cmd, "", specs)
}
pub fn describe(specs: &[Spec], m: &ArgMatches) -> Result<Value> {
    ensure!(
        !m.get_flag("postgres") && !m.contains_id("sqlite"),
        "invalid_input"
    );
    let path = m
        .get_many::<String>("path")
        .unwrap_or_default()
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let commands: Vec<_> = specs
        .iter()
        .filter(|s| path.is_empty() || s.path == path || s.path.starts_with(&format!("{path} ")))
        .map(Spec::describe)
        .collect();
    ensure!(!commands.is_empty(), "invalid_input");
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"commands":commands,
        "schema":{"path":"schema","positional":"optional command path","formats":["text","json"],"database":"none"},"help":"4dt [COMMAND ...] --help",
        "globals":{"--sqlite":"PATH","--postgres":"switch","--json":"switch"},
        "rules":["Select at most one database. Explicit selection required for trust and restore. No selection for verify or schema.",
        "Use --single only with --root. --after needs --scope on search. Without scope use independent --knowledge-after and --work-after.",
        "Choose one output format. Streams reject --json. --markdown excludes --char-offset.",
        "input describes the merged object of named fields. Required fields may come from flags or --input. Supply each once.",
        "Use - for one stdin reader only. --file supplies fileField when set. Import accepts --file -.",
        "Limit --input and text files to 8 MiB. Knowledge bodies are at most 262144 bytes.",
        "Switches take no value. Other non-string fields use JSON values. Use --input for explicit null."],
        "exit":{"success":0,"execution":1,"usage":2}}),
    )
}

pub fn string<'a>(m: &'a ArgMatches, key: &str) -> Option<&'a str> {
    m.get_one::<String>(key).map(String::as_str)
}
pub fn reader(path: &str) -> Result<Box<dyn Read>> {
    Ok(if path == "-" {
        Box::new(std::io::stdin())
    } else {
        Box::new(File::open(path)?)
    })
}
pub fn bytes(path: &str) -> Result<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut data = vec![];
    reader(path)?.take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= LIMIT as usize, "request_too_large");
    Ok(data)
}

pub struct Request<'a> {
    pub spec: &'a Spec,
    pub args: &'a ArgMatches,
    pub fields: Value,
    pub id: Option<String>,
}
impl<'a> Request<'a> {
    pub fn parse(spec: &'a Spec, m: &'a ArgMatches) -> Result<Self> {
        use Op::*;
        let explicit = m.contains_id("sqlite") || m.get_flag("postgres");
        // Global flags from ancestors are available only after clap merges
        // the command levels. Resolve format conflicts before any input I/O.
        if m.get_flag("json") {
            ensure!(
                !(spec.stream || spec.markdown && m.get_flag("markdown")),
                "invalid_input"
            );
        }
        ensure!(
            match spec.op {
                Verify => !explicit,
                Trust | Recover => explicit,
                _ => true,
            },
            "invalid_input"
        );
        let mut stdin = 0;
        for key in ["input", "file", "resolutions"] {
            if m.try_get_one::<String>(key)
                .ok()
                .flatten()
                .is_some_and(|s| s == "-")
            {
                ensure!(
                    key != "file" || spec.text.is_some() || matches!(spec.op, Import(_)),
                    "invalid_path"
                );
                stdin += 1;
            }
        }
        ensure!(stdin <= 1, "invalid_input");
        let mut fields = json!({});
        if spec.has_input()
            && let Some(path) = string(m, "input")
        {
            fields = input::json(&bytes(path)?)?;
            ensure!(fields.is_object(), "invalid_input");
        }
        let object = fields.as_object_mut().unwrap();
        let props = spec.payload["properties"].as_object().unwrap();
        ensure!(
            object.keys().all(|key| props.contains_key(key)),
            "invalid_input"
        );
        for (key, s) in props {
            let name = flag(key);
            let supplied = if spec.switch(key) {
                m.get_flag(&name).then_some(Value::Bool(true))
            } else if let Some(v) = string(m, &name) {
                Some(if string_field(s) {
                    json!(v)
                } else {
                    input::json(v.as_bytes())?
                })
            } else {
                None
            };
            if let Some(value) = supplied {
                ensure!(
                    object.insert(key.clone(), value).is_none(),
                    "duplicate_parameter"
                )
            }
        }
        if let Some(key) = spec.text
            && let Some(path) = string(m, "file")
        {
            ensure!(!object.contains_key(key), "duplicate_parameter");
            object.insert(
                key.into(),
                json!(
                    String::from_utf8(bytes(path)?)
                        .map_err(|_| fourdt_core::Error::from_code("invalid_input"))?
                ),
            );
        }
        for key in spec.payload["required"].as_array().unwrap() {
            ensure!(object.contains_key(key.as_str().unwrap()), "invalid_input")
        }
        for (key, v) in object.iter() {
            if let Some(choices) = props[key]["enum"].as_array() {
                ensure!(choices.contains(v), "invalid_input")
            }
            match props[key]["type"].as_str() {
                Some("string") => ensure!(v.is_string(), "invalid_input"),
                Some("integer") => ensure!(v.is_i64(), "invalid_input"),
                Some("boolean") => ensure!(v.is_boolean(), "invalid_input"),
                _ => {}
            }
        }
        if spec.markdown && m.get_flag("markdown") {
            ensure!(!object.contains_key("charOffset"), "invalid_input")
        }
        if spec.op == Export {
            ensure!(
                fields["single"] != true || fields.get("root").is_some(),
                "invalid_input"
            )
        }
        if spec.op == Search {
            ensure!(
                if fields.get("scope").is_some() {
                    fields.get("knowledgeAfter").is_none() && fields.get("workAfter").is_none()
                } else {
                    fields.get("after").is_none()
                },
                "invalid_input"
            );
        }
        if let Some(key) = spec.position.filter(|&k| k != "item") {
            fields[key] = json!(string(m, key).unwrap());
        }
        let id = spec.mutation.then(|| {
            string(m, "mutation-id")
                .map(str::to_owned)
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
        });
        Ok(Self {
            spec,
            args: m,
            fields,
            id,
        })
    }
}
