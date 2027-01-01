// Owner preferences are never part of a project snapshot or MCP.
use super::*;
use serde::{Deserialize, Serialize};
use std::{env, fs, io::Write};

#[derive(Deserialize, Serialize, Default, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Theme {
    Light,
    Dark,
    #[default]
    System,
}
#[derive(Deserialize, Serialize, Default, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Language {
    #[default]
    Ru,
    En,
}
#[derive(Deserialize, Serialize, Default, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Preferences {
    theme: Theme,
    language: Language,
    dense: bool,
}

fn location() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let dir = absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("APPDATA"))
        .or_else(|| absolute("HOME").map(|p| p.join(".config")))?;
    Some(dir.join("4dt").join("interface.json"))
}

pub(super) fn read() -> Value {
    let data = location().and_then(|p| {
        let file = fs::File::open(p).ok()?;
        if file.metadata().ok()?.len() > 4096 {
            return None;
        }
        serde_json::from_reader::<_, Preferences>(file).ok()
    });
    json!(data.unwrap_or_default())
}

fn write(prefs: &Preferences) -> Result<()> {
    let dest = location().ok_or_else(|| fourdt_core::Error::from_code("no_home"))?;
    let dir = dest
        .parent()
        .ok_or_else(|| fourdt_core::Error::from_code("no_parent"))?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{}.tmp", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.create_new(true).write(true).open(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(&serde_json::to_vec(prefs)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(super) fn save(body: Value) -> Result<Response> {
    let prefs: Preferences = parse(body)?;
    write(&prefs).map_err(|_| fourdt_core::Error::from_code("preferences_unavailable"))?;
    Ok(Json(prefs).into_response())
}
