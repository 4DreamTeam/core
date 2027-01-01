use crate::Result;
use crate::{ExecutionContext, project};
use sqlx::{Any, AnyPool, Transaction, any::AnyPoolOptions, query, query_as, query_scalar};
use std::path::PathBuf;
use uuid::Uuid;

pub(crate) const SCHEMA: i64 = 8;

#[derive(Clone)]
/// Dedicated storage target. Keep credentials out of diagnostics.
pub enum Database {
    /// Local SQLite file path.
    Sqlite(PathBuf),
    /// PostgreSQL connection URL for the selected installation.
    Postgres(String),
}

#[derive(Clone)]
pub(crate) struct Storage {
    pool: AnyPool,
    pub(crate) pg: bool,
    pub(crate) local: bool,
}

pub(crate) type Tx<'a> = Transaction<'a, Any>;

// A URL parser collapses ".." lexically. Let the filesystem traverse symlinks
// first, and only append a missing final filename when creating a database.
fn sqlite_path(path: PathBuf, create: bool) -> Result<PathBuf> {
    let unavailable = || crate::Error::from_code("database_unavailable");
    match path.canonicalize() {
        Ok(resolved) => Ok(resolved),
        Err(err) if create && err.kind() == std::io::ErrorKind::NotFound => {
            let name = path.file_name().ok_or_else(unavailable)?;
            // A dangling symlink or a trailing separator is not a new file.
            ensure!(
                path.as_os_str()
                    .as_encoded_bytes()
                    .ends_with(name.as_encoded_bytes())
                    && path
                        .symlink_metadata()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
                "database_unavailable"
            );
            let parent = path.parent().ok_or_else(unavailable)?;
            let parent = if parent.as_os_str().is_empty() {
                std::env::current_dir()?
            } else {
                parent.canonicalize()?
            };
            Ok(parent.join(name))
        }
        Err(_) => Err(unavailable()),
    }
}

impl Storage {
    pub(crate) async fn connect(db: Database, create: bool) -> Result<Self> {
        sqlx::any::install_default_drivers();
        let (url, pg) = match db {
            Database::Sqlite(path) => {
                let path = sqlite_path(path, create)?;
                ensure!(path.to_str().is_some(), "invalid_request");
                let file = url::Url::from_file_path(&path)
                    .map_err(|_| crate::Error::from_code("invalid_request"))?;
                ensure!(file.host_str().is_none(), "invalid_request");
                #[cfg(unix)]
                if create {
                    use std::os::unix::fs::OpenOptionsExt;
                    // Never create a database with broader permissions than its contents warrant.
                    if let Err(e) = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .open(&path)
                        && e.kind() != std::io::ErrorKind::AlreadyExists
                    {
                        return Err(e.into());
                    }
                }
                let mode = if create && !cfg!(unix) { "rwc" } else { "rw" };
                (format!("sqlite://{}?mode={mode}", file.path()), false)
            }
            Database::Postgres(url) => {
                let addr = url::Url::parse(&url)
                    .map_err(|_| crate::Error::from_code("invalid_request"))?;
                ensure!(
                    matches!(addr.scheme(), "postgres" | "postgresql")
                        && addr.path().len() > 1
                        && matches!(addr.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
                        && addr.query_pairs().all(|(k, v)| match k.as_ref() {
                            "host" => v.starts_with('/'),
                            "sslmode" => v == "disable",
                            _ => false,
                        })
                        && !matches!(addr.path(), "/postgres" | "/template0" | "/template1"),
                    "invalid_database"
                );
                (url, true)
            }
        };
        let pool = AnyPoolOptions::new()
            .max_connections(if pg { 4 } else { 1 })
            .after_connect(move |conn, _| {
                Box::pin(async move {
                    if pg {
                        query("SET search_path TO fourdt_core, pg_temp")
                            .execute(&mut *conn)
                            .await?;
                    } else {
                        query("PRAGMA foreign_keys = ON")
                            .execute(&mut *conn)
                            .await?;
                        query("PRAGMA busy_timeout = 5000")
                            .execute(&mut *conn)
                            .await?;
                    }
                    Ok(())
                })
            })
            .connect(&url)
            .await
            .map_err(|_| crate::Error::from_code("database_unavailable"))?;
        Ok(Self {
            pool,
            pg,
            local: false,
        })
    }
    pub async fn begin(&self, write: bool) -> Result<Tx<'static>> {
        let statement = match (self.pg, write) {
            (false, true) => "BEGIN IMMEDIATE",
            (true, false) => "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
            (true, true) => "BEGIN ISOLATION LEVEL READ COMMITTED",
            (false, false) => "BEGIN",
        };
        Ok(self.pool.begin_with(statement).await?)
    }
    pub async fn lock(&self, tx: &mut Tx<'_>, id: &str) -> Result<()> {
        let sql = if self.pg {
            "SELECT project_id FROM projects WHERE project_id=$1 FOR UPDATE"
        } else {
            "SELECT project_id FROM projects WHERE project_id=$1"
        };
        ensure!(
            query(sql)
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
                .is_some(),
            "resource_unavailable"
        );
        Ok(())
    }

    async fn schema_lock(&self, tx: &mut Tx<'_>) -> Result<()> {
        if self.pg {
            query("SELECT pg_advisory_xact_lock(412841905)")
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }

    async fn table(&self, tx: &mut Tx<'_>, name: &str) -> Result<bool> {
        let count: i64 = query_scalar(if self.pg {
            "SELECT count(*) FROM pg_catalog.pg_tables WHERE schemaname='fourdt_core' AND tablename=$1"
        } else {
            "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name=$1"
        }).bind(name).fetch_one(&mut **tx).await?;
        Ok(count == 1)
    }

    pub(crate) async fn prepare(&self, tx: &mut Tx<'_>, host: &str, create: bool) -> Result<bool> {
        if create {
            self.schema_lock(tx).await?;
        }
        if self.table(tx, "core_schema").await? {
            let (version, mode): (i64, String) =
                query_as("SELECT schema_version,host FROM core_schema WHERE singleton=1")
                    .fetch_one(&mut **tx)
                    .await?;
            ensure!(version == SCHEMA, "unsupported_schema");
            ensure!(mode == host, "wrong_host");
            crate::layout::check(tx, self.pg).await?;
            return Ok(false);
        }
        ensure!(create, "database_unavailable");
        let occupied: i64 = query_scalar(if self.pg {
            "SELECT count(*) FROM pg_namespace n
             WHERE n.nspname NOT IN ('pg_catalog','information_schema','pg_toast') AND
              (n.nspname <> 'public' OR EXISTS (SELECT FROM pg_class WHERE relnamespace=n.oid)
               OR EXISTS (SELECT FROM pg_proc WHERE pronamespace=n.oid)
               OR EXISTS (SELECT FROM pg_type WHERE typnamespace=n.oid))"
        } else {
            "SELECT count(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'"
        })
        .fetch_one(&mut **tx)
        .await?;
        ensure!(occupied == 0, "database_occupied");
        if self.pg {
            query("CREATE SCHEMA fourdt_core")
                .execute(&mut **tx)
                .await?;
        }
        install(tx, host, self.pg).await?;
        Ok(true)
    }

    pub async fn embedded(db: Database, create: bool) -> Result<Self> {
        let store = Self::connect(db, create).await?;
        let mut tx = store.begin(create).await?;
        store.prepare(&mut tx, "embedded", create).await?;
        tx.commit().await?;
        Ok(store)
    }

    pub async fn local(
        db: Database,
        init: Option<(&str, &str)>,
    ) -> Result<(Self, ExecutionContext)> {
        let mut store = Self::connect(db, init.is_some()).await?;
        store.local = true;
        let mut tx = store.begin(init.is_some()).await?;
        let fresh = store.prepare(&mut tx, "standalone", init.is_some()).await?;
        if fresh {
            let (name, brief) = init.expect("initialization requested");
            let scope = ExecutionContext::new(Uuid::new_v4(), Uuid::new_v4());
            provision(&mut tx, &scope, name, brief, "en").await?;
            bind_local(&mut tx, &scope).await?;
        }
        let scope = local_scope(&mut tx).await?;
        ensure!(
            query_scalar::<_, i64>("SELECT COUNT(*) FROM projects")
                .fetch_one(&mut *tx)
                .await?
                == 1,
            "invalid_standalone_binding"
        );
        if let Some((name, brief)) = init {
            let original = project::load(&mut tx, &scope.project_id, Some(1)).await?;
            ensure!(
                name == original.name && brief == original.brief,
                "initialization_conflict"
            );
        }
        tx.commit().await?;
        Ok((store, scope))
    }
}

async fn install(tx: &mut Tx<'_>, host: &str, pg: bool) -> Result<()> {
    for ddl in include_str!("schema.sql")
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        query(ddl).execute(&mut **tx).await?;
    }
    // Both public addresses and their UUIDs are write-once. Host FKs only
    // protect IDs already referenced, so enforce this for unlinked rows too.
    if pg {
        query(
            "CREATE FUNCTION fourdt_core.reject_identity_change() RETURNS trigger
               LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'immutable_identity'; END $$",
        )
        .execute(&mut **tx)
        .await?;
    }
    // SQLite GLOB has no repetition operator. Expand the canonical UUID pattern at compile time.
    macro_rules! hex4 {
        () => {
            "[0-9a-f][0-9a-f][0-9a-f][0-9a-f]"
        };
    }
    macro_rules! uuid_check {
        ($prefix:literal) => {
            concat!(
                $prefix,
                " NOT GLOB '",
                concat!(
                    hex4!(),
                    hex4!(),
                    "-",
                    hex4!(),
                    "-",
                    hex4!(),
                    "-",
                    hex4!(),
                    "-"
                ),
                concat!(hex4!(), hex4!(), hex4!()),
                "' BEGIN SELECT RAISE(ABORT,'invalid_uuid'); END"
            )
        };
    }
    let guards = if pg {
        [
            "ALTER TABLE tasks ADD CHECK (task_id = task_id::uuid::text)",
            "ALTER TABLE knowledge ADD CHECK (record_id = record_id::uuid::text)",
            "CREATE TRIGGER tasks_identity BEFORE UPDATE OF project_id,item,task_id ON tasks
             FOR EACH ROW WHEN (NEW.project_id<>OLD.project_id OR NEW.item<>OLD.item OR NEW.task_id<>OLD.task_id)
             EXECUTE FUNCTION fourdt_core.reject_identity_change()",
            "CREATE TRIGGER knowledge_identity BEFORE UPDATE OF project_id,doc_key,record_id ON knowledge
             FOR EACH ROW WHEN (NEW.project_id<>OLD.project_id OR NEW.doc_key<>OLD.doc_key OR NEW.record_id<>OLD.record_id)
             EXECUTE FUNCTION fourdt_core.reject_identity_change()",
        ]
    } else {
        [
            uuid_check!("CREATE TRIGGER tasks_uuid BEFORE INSERT ON tasks WHEN NEW.task_id"),
            uuid_check!("CREATE TRIGGER knowledge_uuid BEFORE INSERT ON knowledge WHEN NEW.record_id"),
            "CREATE TRIGGER tasks_identity BEFORE UPDATE OF project_id,item,task_id ON tasks
             WHEN NEW.project_id<>OLD.project_id OR NEW.item<>OLD.item OR NEW.task_id<>OLD.task_id
             BEGIN SELECT RAISE(ABORT,'immutable_identity'); END",
            "CREATE TRIGGER knowledge_identity BEFORE UPDATE OF project_id,doc_key,record_id ON knowledge
             WHEN NEW.project_id<>OLD.project_id OR NEW.doc_key<>OLD.doc_key OR NEW.record_id<>OLD.record_id
             BEGIN SELECT RAISE(ABORT,'immutable_identity'); END",
        ]
    };
    for ddl in guards {
        query(ddl).execute(&mut **tx).await?;
    }
    query("INSERT INTO core_schema(singleton,schema_version,host) VALUES(1,$1,$2)")
        .bind(SCHEMA)
        .bind(host)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn local_scope(tx: &mut Tx<'_>) -> Result<ExecutionContext> {
    let (p, a): (String, String) =
        query_as("SELECT project_id,actor_id FROM local_installation WHERE singleton=1")
            .fetch_one(&mut **tx)
            .await?;
    Ok(ExecutionContext::new(
        Uuid::parse_str(&p)?,
        Uuid::parse_str(&a)?,
    ))
}

async fn bind_local(tx: &mut Tx<'_>, scope: &ExecutionContext) -> Result<()> {
    query("INSERT INTO local_installation(singleton,project_id,actor_id) VALUES(1,$1,$2)")
        .bind(&scope.project_id)
        .bind(&scope.actor_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn provision(
    tx: &mut Tx<'_>,
    scope: &ExecutionContext,
    name: &str,
    brief: &str,
    language: &str,
) -> Result<()> {
    query("INSERT INTO projects(project_id) VALUES ($1)")
        .bind(&scope.project_id)
        .execute(&mut **tx)
        .await?;
    project::initialize(tx, scope, name, brief, language).await?;
    query("INSERT INTO work_state(project_id,next_item) VALUES ($1,1)")
        .bind(&scope.project_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
