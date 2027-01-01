//! Administrative operations for a single Standalone installation.
//! Available with `standalone`. Only trusted owners may run them. No MCP routes.
//! Pause writers when comparing successive snapshots. Use a fresh destination.
//!
//! ```no_run
//! use fourdt_core::{Database, maintenance};
//! use std::path::Path;
//!
//! # async fn check(source: Database, destination: Database, path: &Path) -> fourdt_core::Result<()> {
//! let before = maintenance::doctor(source.clone()).await?;
//! let rebuilt = maintenance::reindex(source.clone()).await?;
//! assert!(rebuilt.reindexed);
//! assert_eq!(before, rebuilt.project);
//! let backup = maintenance::backup(source, path).await?;
//! assert_eq!(backup.bytes, path.metadata()?.len());
//! let trial = maintenance::verify(path).await?;
//! assert_eq!(trial.project, backup.project);
//! let recovered = maintenance::restore(destination, path).await?;
//! assert_eq!(trial, recovered);
//! println!("Restored {} rows", recovered.rows);
//! # Ok(()) }
//! ```
mod archive;
use crate::Result;
use crate::{Database, Engine, Permission, ProjectReport, integrity, storage};
use serde::Serialize;
use std::path::Path;

/// A rebuilt and rechecked search index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReindexReport {
    /// Snapshot after rebuilding both indexes.
    #[serde(flatten)]
    pub project: ProjectReport,
    /// True once the rebuild transaction commits.
    pub reindexed: bool,
}

/// A published Standalone archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupReport {
    /// Snapshot captured by the archive.
    #[serde(flatten)]
    pub project: ProjectReport,
    /// Compressed archive size in bytes.
    pub bytes: u64,
}

/// A completed restore, including a disposable trial by [`verify`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    /// Snapshot checked before committing the destination.
    #[serde(flatten)]
    pub project: ProjectReport,
    /// Inserted archive rows across all tables, excluding the recreated schema marker.
    pub rows: u64,
}

/// Check the entire installation as its trusted owner in a read transaction.
/// Storage or integrity failures return an error without repairing data.
pub async fn doctor(db: Database) -> Result<ProjectReport> {
    let engine = Engine::open(db).await?;
    let mut tx = engine.begin(Permission::Read).await?;
    let report = inspect(&mut tx, engine.store.pg, false).await?;
    tx.commit().await?;
    Ok(report)
}

/// Rebuild search indexes as owner. Failed integrity checks roll back the rebuild.
pub async fn reindex(db: Database) -> Result<ReindexReport> {
    let engine = Engine::open(db).await?;
    let mut tx = engine.begin(Permission::Write).await?;
    inspect(&mut tx, engine.store.pg, true).await?;
    let project = inspect(&mut tx, engine.store.pg, false).await?;
    tx.commit().await?;
    Ok(ReindexReport {
        project,
        reindexed: true,
    })
}

/// Validate and publish an owner snapshot. Requires a new path and hard link support.
/// An I/O error during directory sync may leave the published file in place.
pub async fn backup(db: Database, path: &Path) -> Result<BackupReport> {
    let engine = Engine::open(db).await?;
    let mut tx = engine.begin(Permission::Read).await?;
    let project = inspect(&mut tx, engine.store.pg, false).await?;
    let pending = archive::Pending::write(&mut tx, path).await?;
    tx.commit().await?;
    Ok(BackupReport {
        project,
        bytes: pending.publish(path)?,
    })
}

/// Load as owner into an empty database. Invalid archives and failed integrity
/// checks abort the transaction. An existing installation is refused.
pub async fn restore(db: Database, path: &Path) -> Result<RestoreReport> {
    let input = std::fs::File::open(path)?;
    ensure!(input.metadata()?.is_file(), "expected_backup_file");
    let store = storage::Storage::connect(db, true).await?;
    let mut tx = store.begin(true).await?;
    ensure!(
        store.prepare(&mut tx, "standalone", true).await?,
        "restore_requires_empty_database"
    );
    let rows = archive::load(&mut tx, input).await?;
    let project = inspect(&mut tx, store.pg, false).await?;
    tx.commit().await?;
    Ok(RestoreReport { project, rows })
}

struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Verify by actually restoring into a private, disposable SQLite database.
/// Requires access to the archive and temporary space. Propagates restore errors.
pub async fn verify(path: &Path) -> Result<RestoreReport> {
    let temp = std::env::temp_dir().join(format!("4dt-verify-{}", uuid::Uuid::new_v4()));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&temp)?;
    let dir = Scratch(temp);
    let db = Database::Sqlite(dir.0.join("trial.sqlite"));
    restore(db, path).await
}

async fn inspect(tx: &mut crate::Tx<'_>, pg: bool, rebuild: bool) -> Result<ProjectReport> {
    use sqlx::{query, query_scalar};
    if !pg {
        ensure!(
            query_scalar::<_, String>("PRAGMA integrity_check")
                .fetch_one(&mut **tx)
                .await?
                == "ok",
            "sqlite_integrity_error"
        );
        ensure!(
            query("PRAGMA foreign_key_check")
                .fetch_optional(&mut **tx)
                .await?
                .is_none(),
            "foreign_key_error"
        );
    }
    let scope = storage::local_scope(tx).await?;
    let p = scope.project_id();

    ensure!(
        query_scalar::<_, i64>("SELECT COUNT(*) FROM projects")
            .fetch_one(&mut **tx)
            .await?
            == 1,
        "invalid_installation"
    );
    integrity::inspect(tx, p, rebuild).await
}
