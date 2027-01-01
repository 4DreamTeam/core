//! Selection and trust are resolved before handing any database to Core.
use super::{catalog::Op, parse::string};
use clap::ArgMatches;
use fourdt_core::Result;
use fourdt_core::{Database, Engine};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

fn sqlite(path: &str) -> Result<Database> {
    ensure!(!path.trim().is_empty(), "invalid_database");
    Ok(Database::Sqlite(path.into()))
}
fn postgres() -> Result<Database> {
    let url = env::var("FOURDT_POSTGRES_URL")
        .map_err(|_| fourdt_core::Error::from_code("invalid_database"))?;
    ensure!(!url.trim().is_empty(), "invalid_database");
    Ok(Database::Postgres(url))
}
fn explicit(m: &ArgMatches) -> Result<Option<Database>> {
    if m.get_flag("postgres") {
        return postgres().map(Some);
    }
    string(m, "sqlite").map(sqlite).transpose()
}
fn environment() -> Result<Option<Database>> {
    match (env::var_os("FOURDT_SQLITE"), env::var_os("FOURDT_POSTGRES")) {
        (None, None) => Ok(None),
        (Some(p), None) => sqlite(
            p.to_str()
                .ok_or_else(|| fourdt_core::Error::from_code("invalid_database"))?,
        )
        .map(Some),
        (None, Some(v)) if v == "1" => postgres().map(Some),
        _ => bail!("invalid_database"),
    }
}
fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn directory(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}
pub fn new_file(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}
fn store(create: bool) -> Result<PathBuf> {
    let home = env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| fourdt_core::Error::from_code("no_home"))?;
    let path = home.canonicalize()?.join(".fourdt-trust");
    if !exists(&path)? {
        ensure!(create, "untrusted_project");
        directory(&path)?;
    }
    let info = fs::symlink_metadata(&path)?;
    ensure!(info.is_dir(), "untrusted_project");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(info.mode() & 0o077 == 0, "untrusted_project");
    }
    Ok(path)
}
fn nearest() -> Result<PathBuf> {
    for root in env::current_dir()?.ancestors() {
        let dir = root.join(".4dt");
        if exists(&dir)? {
            return Ok(dir);
        }
    }
    bail!("project_not_found")
}

// Intentionally a one-line TOML subset. No escapes, interpolation or URLs.
fn config(dir: &Path) -> Result<Database> {
    ensure!(fs::symlink_metadata(dir)?.is_dir(), "invalid_config");
    let path = dir.join("config.toml");
    let meta =
        fs::symlink_metadata(&path).map_err(|_| fourdt_core::Error::from_code("invalid_config"))?;
    ensure!(meta.is_file() && meta.len() <= 4096, "invalid_config");
    let data =
        fs::read_to_string(path).map_err(|_| fourdt_core::Error::from_code("invalid_config"))?;
    let (key, value) = data
        .trim()
        .split_once('=')
        .ok_or_else(|| fourdt_core::Error::from_code("invalid_config"))?;
    match (key.trim(), value.trim()) {
        ("postgres", "true") => postgres(),
        ("sqlite", raw) => {
            let name = raw
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or_else(|| fourdt_core::Error::from_code("invalid_config"))?;
            ensure!(
                !name.trim().is_empty()
                    && !name.contains(['"', '\\'])
                    && !name.chars().any(char::is_control),
                "invalid_config"
            );
            let path = dir.join(name);
            for component in path.ancestors() {
                ensure!(
                    !fs::symlink_metadata(component)?.is_symlink(),
                    "untrusted_project"
                );
            }
            Ok(Database::Sqlite(path.canonicalize()?))
        }
        _ => bail!("invalid_config"),
    }
}

fn identity(db: &Database) -> Result<String> {
    match db {
        Database::Sqlite(p) => {
            let canonical = p.canonicalize()?;
            let info = canonical.metadata()?;
            for suffix in ["-wal", "-shm", "-journal"] {
                let mut sidecar = canonical.as_os_str().to_owned();
                sidecar.push(suffix);
                let path = Path::new(&sidecar);
                if exists(path)? {
                    let meta = fs::symlink_metadata(path)?;
                    ensure!(meta.is_file(), "untrusted_project");
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        ensure!(meta.nlink() == 1, "untrusted_project");
                    }
                }
            }
            ensure!(info.is_file(), "invalid_database");
            #[cfg(unix)]
            let file = {
                use std::os::unix::fs::MetadataExt;
                ensure!(info.nlink() == 1, "untrusted_project");
                format!("{}:{}", info.dev(), info.ino())
            };
            #[cfg(not(unix))]
            let file = format!("{:?}", info.created()?);
            Ok(format!(
                "sqlite:{file}:{}",
                canonical
                    .to_str()
                    .ok_or_else(|| fourdt_core::Error::from_code("invalid_path"))?
            ))
        }
        Database::Postgres(url) => {
            let parsed = url::Url::parse(url)
                .map_err(|_| fourdt_core::Error::from_code("invalid_database"))?;
            ensure!(
                parsed.port().is_some() && !parsed.username().is_empty(),
                "invalid_database"
            );
            for (key, value) in parsed.query_pairs() {
                if key == "host" {
                    let path = Path::new(value.as_ref());
                    ensure!(
                        path.is_absolute() && path.canonicalize()? == path,
                        "invalid_database"
                    );
                }
            }
            Ok(format!("postgres:{url}"))
        }
    }
}
fn pin(dir: &Path, db: &Database, create: bool) -> Result<()> {
    let path = dir.canonicalize()?;
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(identity(db)?);
    let marker = store(create)?.join(hex::encode(hash.finalize()));
    if create && !exists(&marker)? {
        new_file(&marker, b"4dt\n")?
    }
    ensure!(
        fs::symlink_metadata(marker).is_ok_and(|m| m.is_file()),
        "untrusted_project"
    );
    Ok(())
}
pub fn select(m: &ArgMatches, op: Op) -> Result<Database> {
    if let Some(db) = explicit(m)? {
        if op == Op::Trust {
            let dir = nearest()?;
            let found = config(&dir)?;
            ensure!(identity(&db)? == identity(&found)?, "untrusted_project");
            pin(&dir, &found, true)?;
        }
        return Ok(db);
    }
    if let Some(db) = environment()? {
        return Ok(db);
    }
    let dir = nearest()?;
    let db = config(&dir)?;
    pin(&dir, &db, false)?;
    Ok(db)
}
pub async fn init(m: &ArgMatches, name: &str, brief: &str) -> Result<Engine> {
    fourdt_core::Project::validate_initial(name, brief)?;
    if let Some(db) = explicit(m)? {
        return Engine::init(db, name, brief).await;
    }
    if let Some(db) = environment()? {
        return Engine::init(db, name, brief).await;
    }
    // Never follow a parent on init, or create a file in a pre-existing directory.
    let dir = env::current_dir()?.join(".4dt");
    if exists(&dir)? {
        let db = config(&dir)?;
        pin(&dir, &db, false)?;
        Engine::open(db.clone()).await?;
        return Engine::init(db, name, brief).await;
    }
    store(true)?;
    directory(&dir)?;
    new_file(&dir.join(".gitignore"), b"*\n")?;
    let db = Database::Sqlite(dir.join("project.sqlite"));
    let engine = Engine::init(db.clone(), name, brief).await?;
    new_file(&dir.join("config.toml"), b"sqlite = \"project.sqlite\"\n")?;
    pin(&dir, &db, true)?;
    Ok(engine)
}
