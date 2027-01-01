//! Gzip stream of typed JSON rows. No SQL or identifiers from the input.
use crate::Result;
use crate::{Tx, layout::TABLES, storage::SCHEMA};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use futures_util::TryStreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Row, query};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

const MAX_ROW: usize = 32 * 1024 * 1024;
fn magic() -> String {
    format!("4dt-backup/1 schema={SCHEMA}\n")
}
fn marker(table: &str, fields: &str) -> String {
    format!("@{table} {fields}\n")
}

pub(super) struct Pending(PathBuf);
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Pending {
    pub async fn write(tx: &mut Tx<'_>, path: &Path) -> Result<Self> {
        ensure!(!path.try_exists()?, "destination_exists");
        let tmp = path.with_file_name(format!(".4dt-{}.tmp", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&tmp)?;
        let pending = Pending(tmp);
        let mut out = GzEncoder::new(BufWriter::new(file), Compression::fast());
        let mut hash = Sha256::new();
        let mut emit = |line: &[u8]| -> Result<()> {
            ensure!(line.len() <= MAX_ROW, "backup_row_too_large");
            hash.update(line);
            out.write_all(line)?;
            Ok(())
        };
        emit(magic().as_bytes())?;
        let mut buf = Vec::new();
        // core_schema is fixed by the header and recreated by prepare().
        for &(table, fields, kinds) in &TABLES[1..] {
            emit(marker(table, fields).as_bytes())?;
            let sql = format!("SELECT {fields} FROM {table}");
            // Both identifiers and the column list come from layout::TABLES.
            let mut rows = query(sqlx::AssertSqlSafe(sql)).fetch(&mut **tx);
            while let Some(row) = rows.try_next().await? {
                buf.clear();
                buf.push(b'[');
                for (i, t) in kinds.bytes().enumerate() {
                    if i > 0 {
                        buf.push(b',');
                    }
                    if t == b'i' {
                        serde_json::to_writer(&mut buf, &row.try_get::<Option<i64>, _>(i)?)?;
                    } else {
                        serde_json::to_writer(&mut buf, &row.try_get::<Option<String>, _>(i)?)?;
                    }
                }
                buf.extend_from_slice(b"]\n");
                emit(&buf)?;
            }
        }
        writeln!(out, "sha256 {}", hex::encode(hash.finalize()))?;
        let mut file = out.finish()?;
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(pending)
    }

    pub fn publish(self, path: &Path) -> Result<u64> {
        let len = self.0.metadata()?.len();
        // Publish atomically without clobbering an existing file.
        std::fs::hard_link(&self.0, path)?;
        #[cfg(unix)]
        File::open(
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?
        .sync_all()?;
        Ok(len)
    }
}

fn line(input: &mut impl BufRead) -> Result<String> {
    let mut s = String::new();
    input
        .take(MAX_ROW as u64 + 1)
        .read_line(&mut s)
        .map_err(|_| crate::Error::from_code("invalid_backup"))?;
    ensure!(
        s.len() <= MAX_ROW && s.ends_with('\n'),
        "invalid_backup_line"
    );
    Ok(s)
}

async fn insert(
    tx: &mut Tx<'_>,
    table: &'static str,
    fields: &'static str,
    kinds: &'static str,
    batch: &[Vec<Value>],
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut n = 0;
    let rows = batch
        .iter()
        .map(|_| {
            let names = (0..kinds.len())
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect::<Vec<_>>();
            format!("({})", names.join(","))
        })
        .collect::<Vec<_>>();
    let sql = format!("INSERT INTO {table}({fields}) VALUES {}", rows.join(","));
    // Only schema constants and generated slot numbers enter SQL. Rows are bound below.
    let mut stmt = query(sqlx::AssertSqlSafe(sql));
    for row in batch {
        ensure!(row.len() == kinds.len(), "invalid_backup_width");
        for (v, t) in row.iter().zip(kinds.bytes()) {
            stmt = match (t, v) {
                (b'i', Value::Null) => stmt.bind(None::<i64>),
                (b's', Value::Null) => stmt.bind(None::<String>),
                (b'i', Value::Number(x)) if x.is_i64() => stmt.bind(x.as_i64().unwrap()),
                (b's', Value::String(s)) if !s.contains('\0') => stmt.bind(s),
                _ => bail!("invalid_backup_value"),
            }
        }
    }
    stmt.execute(&mut **tx)
        .await
        .map_err(|_| crate::Error::from_code("restore_failed"))?;
    Ok(())
}

pub(super) async fn load(tx: &mut Tx<'_>, file: File) -> Result<u64> {
    let mut input = BufReader::new(GzDecoder::new(BufReader::new(file)));
    let mut hash = Sha256::new();
    let header = line(&mut input)?;
    ensure!(header == magic(), "unsupported_backup");
    hash.update(header);
    let mut current = line(&mut input)?;
    let mut count = 0;
    // core_schema is fixed by the header and recreated by prepare().
    for &(table, fields, kinds) in &TABLES[1..] {
        ensure!(current == marker(table, fields), "invalid_backup_table");
        hash.update(&current);
        let mut batch = Vec::new();
        let mut bytes = 0;
        loop {
            current = line(&mut input)?;
            if !current.starts_with('[') {
                break;
            }
            hash.update(&current);
            batch.push(
                serde_json::from_str::<Vec<Value>>(&current)
                    .map_err(|_| crate::Error::from_code("invalid_backup"))?,
            );
            count += 1;
            bytes += current.len();
            if batch.len() >= 50 || bytes >= 1024 * 1024 {
                insert(tx, table, fields, kinds, &batch).await?;
                batch.clear();
                bytes = 0;
            }
        }
        insert(tx, table, fields, kinds, &batch).await?;
    }
    ensure!(
        current == format!("sha256 {}\n", hex::encode(hash.finalize())),
        "backup_checksum_mismatch"
    );
    ensure!(
        input.fill_buf()?.is_empty() && input.into_inner().into_inner().fill_buf()?.is_empty(),
        "trailing_backup_data"
    );
    Ok(count)
}
