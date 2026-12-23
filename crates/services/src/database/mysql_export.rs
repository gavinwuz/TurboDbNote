//! Internal ordinary-table SQL export; no CLI and no grid-preview limits.
use super::*;
use futures_util::TryStreamExt;
use sqlx::{Connection, Row};
pub(super) fn fail(error: sqlx::Error) -> String {
    if let sqlx::Error::Database(error) = &error {
        let code = error.code().unwrap_or_default();
        if code.bytes().all(|b| b.is_ascii_alphanumeric()) && code.len() <= 8 {
            let number = error
                .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
                .map(|e| e.number())
                .unwrap_or(0);
            return format!("export.builtin.failed [SQLSTATE={code}, code={number}]");
        }
    }
    "export.builtin.failed".into()
}
pub(super) async fn connect(e: &Endpoint) -> Result<sqlx::MySqlConnection, String> {
    let p = &e.profile;
    let mut options = sqlx::mysql::MySqlConnectOptions::new()
        .host(&p.host)
        .port(p.port)
        .username(&p.user)
        .database(&p.database)
        .charset("utf8mb4")
        .ssl_mode(match p.tls {
            TlsMode::Disabled => sqlx::mysql::MySqlSslMode::Disabled,
            TlsMode::Required => sqlx::mysql::MySqlSslMode::Required,
            TlsMode::VerifyIdentity => sqlx::mysql::MySqlSslMode::VerifyIdentity,
        });
    if !e.password.is_empty() {
        options = options.password(&e.password);
    }
    use sqlx::ConnectOptions;
    options = options.disable_statement_logging();
    if !p.ca.is_empty() {
        options = options.ssl_ca(&p.ca);
    }
    if !p.client_cert.is_empty() {
        options = options
            .ssl_client_cert(&p.client_cert)
            .ssl_client_key(&p.client_key);
    }
    let mut db = tokio::time::timeout(
        Duration::from_secs(p.timeout_seconds.clamp(1, 60)),
        sqlx::MySqlConnection::connect_with(&options),
    )
    .await
    .map_err(|_| "export.builtin.timeout".to_string())?
    .map_err(fail)?;
    ensure_mode(&mut db).await?;
    Ok(db)
}
pub(super) async fn ensure_mode(db: &mut sqlx::MySqlConnection) -> Result<(), String> {
    let mode: String =
        sqlx::query_scalar("SELECT CAST(@@SESSION.sql_mode AS CHAR CHARACTER SET utf8mb4)")
            .fetch_one(db)
            .await
            .map_err(fail)?;
    if mode
        .split(',')
        .any(|m| matches!(m, "NO_BACKSLASH_ESCAPES" | "ANSI_QUOTES"))
    {
        return Err("script.error.mode".into());
    }
    Ok(())
}
fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "export.builtin.failed".to_string())
}
pub(super) fn run<T>(
    e: &Endpoint,
    c: &Control,
    future: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    runtime()?.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(e.profile.execution_timeout(), future) => result.map_err(|_| "export.builtin.timeout".to_string())?,
            _ = async { loop { tokio::time::sleep(Duration::from_millis(100)).await; if c.is_cancelled() { break; } } } => Err("export.builtin.cancelled".into()),
        }
    })
}
pub(super) fn run_export<T>(
    c: &Control,
    future: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    // Large built-in dumps are bounded by cancellation and the transaction snapshot.
    // The normal query timeout (often 300s) is too short for a valid 179k+ row export.
    runtime()?.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(crate::timeout_policy::export_timeout(), future) => result.map_err(|_| "export.builtin.timeout".to_string())?,
            _ = async { loop { tokio::time::sleep(Duration::from_millis(100)).await; if c.is_cancelled() { break; } } } => Err("export.builtin.cancelled".into()),
        }
    })
}

pub(super) fn preflight(e: &Endpoint, c: &Control) -> Result<String, String> {
    c.check()?;
    run(e, c, async {
        let mut db = connect(e).await?;
        sqlx::query("SELECT 1")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        Ok("utf8mb4".into())
    })
}
pub(super) fn id(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}
pub(super) fn export(
    e: &Endpoint,
    path: &Path,
    contents: Contents,
    options: &Options,
    c: &Control,
    tx: &async_channel::Sender<Event>,
) -> Result<(), String> {
    run_export(c, async {
        let mut db = connect(e).await?;
        sqlx::raw_sql("SET time_zone='+00:00'")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        // Definitions are read before the snapshot, with a second check after reading data.
        let all=sqlx::query("SELECT TABLE_NAME,CAST(TABLE_TYPE AS CHAR CHARACTER SET utf8mb4),ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA=? ORDER BY TABLE_NAME LIMIT 20001").bind(&e.profile.database).fetch_all(&mut db).await.map_err(fail)?;
        if all.len() > 20000 {
            return Err("export.builtin.limit".into());
        }
        let mut tables = all
            .iter()
            .filter(|r| {
                options
                    .tables
                    .as_ref()
                    .is_none_or(|names| names.contains(&r.get::<String, _>(0)))
                    && (options.views || r.get::<String, _>(1) == "BASE TABLE")
            })
            .collect::<Vec<_>>();
        if let Some(order) = &options.tables {
            tables.sort_by_key(|row| {
                order
                    .iter()
                    .position(|name| *name == row.get::<String, _>(0))
                    .unwrap_or(usize::MAX)
            });
        }
        if options.tables.as_ref().is_some_and(|names| {
            names
                .iter()
                .any(|n| !tables.iter().any(|r| r.get::<String, _>(0) == *n))
        }) {
            return Err("export.builtin.target".into());
        }
        if tables.iter().any(|r| r.get::<String, _>(1) != "BASE TABLE") {
            return Err("export.builtin.objects".into());
        }
        for (enabled, query) in [
            (
                options.triggers,
                "SELECT COUNT(*) FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA=?",
            ),
            (
                options.routines,
                "SELECT COUNT(*) FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA=?",
            ),
            (
                options.events,
                "SELECT COUNT(*) FROM information_schema.EVENTS WHERE EVENT_SCHEMA=?",
            ),
        ] {
            if enabled
                && sqlx::query_scalar::<_, i64>(query)
                    .bind(&e.profile.database)
                    .fetch_one(&mut db)
                    .await
                    .map_err(fail)?
                    > 0
            {
                return Err("export.builtin.objects".into());
            }
        }
        if contents.data
            && tables.iter().any(|r| {
                !r.try_get::<String, _>(2)
                    .is_ok_and(|v| v.eq_ignore_ascii_case("InnoDB"))
            })
        {
            return Err("export.builtin.engine".into());
        }
        let version: String = sqlx::query_scalar("SELECT VERSION()")
            .fetch_one(&mut db)
            .await
            .map_err(fail)?;
        let version = version.split('-').next().unwrap_or("");
        if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return Err("export.builtin.failed".into());
        }
        let mut out = BufWriter::new(File::create(path).map_err(io_error)?);
        writeln!(out, "-- Server version {version}").map_err(io_error)?;
        writeln!(out,"-- TurboDBNote internal MySQL ordinary-table export\nSET NAMES utf8mb4;\nSET @TDBN_OLD_TZ=@@time_zone;\nSET @TDBN_OLD_FK=@@foreign_key_checks;\nSET @TDBN_OLD_MODE=@@sql_mode;\nSET time_zone='+00:00';\nSET sql_mode='NO_AUTO_VALUE_ON_ZERO';\nSET FOREIGN_KEY_CHECKS=0;").map_err(io_error)?;
        sqlx::raw_sql("SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        sqlx::raw_sql("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        let mut total_rows = 0;
        for (index, table) in tables.iter().enumerate() {
            c.check()?;
            let name = table.get::<String, _>(0);
            let quoted = id(&name);
            let ddl = sqlx::raw_sql(&format!("SHOW CREATE TABLE {quoted}"))
                .fetch_one(&mut db)
                .await
                .map_err(fail)?
                .try_get_unchecked::<String, _>(1)
                .map_err(fail)?;
            if contents.schema {
                let ddl = ddl.replacen("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS ", 1);
                writeln!(out, "{ddl};").map_err(io_error)?;
            }
            let columns=sqlx::query("SELECT COLUMN_NAME,CAST(DATA_TYPE AS CHAR CHARACTER SET utf8mb4),CHARACTER_SET_NAME,EXTRA FROM information_schema.COLUMNS WHERE TABLE_SCHEMA=? AND TABLE_NAME=? ORDER BY ORDINAL_POSITION").bind(&e.profile.database).bind(&name).fetch_all(&mut db).await.map_err(fail)?;
            let columns = columns
                .iter()
                .filter(|r| {
                    !r.get::<String, _>(3).contains("VIRTUAL GENERATED")
                        && !r.get::<String, _>(3).contains("STORED GENERATED")
                })
                .collect::<Vec<_>>();
            if columns.iter().any(|r| {
                matches!(
                    r.get::<String, _>(1).as_str(),
                    "geometry"
                        | "point"
                        | "linestring"
                        | "polygon"
                        | "multipoint"
                        | "multilinestring"
                        | "multipolygon"
                        | "geometrycollection"
                )
            }) {
                return Err("export.builtin.objects".into());
            }
            if contents.data && !columns.is_empty() {
                let fields = columns
                    .iter()
                    .map(|r| id(&r.get::<String, _>(0)))
                    .collect::<Vec<_>>();
                let query = format!(
                    "SELECT {} FROM {quoted}",
                    fields
                        .iter()
                        .zip(&columns)
                        .map(|(n, c)| {
                            if matches!(
                                c.get::<String, _>(1).as_str(),
                                "tinyint"
                                    | "smallint"
                                    | "mediumint"
                                    | "int"
                                    | "bigint"
                                    | "decimal"
                                    | "float"
                                    | "double"
                                    | "date"
                                    | "datetime"
                                    | "timestamp"
                                    | "time"
                                    | "year"
                                    | "json"
                            ) {
                                format!("CASE WHEN OCTET_LENGTH({n})>16777216 THEN '!' ELSE HEX(CAST({n} AS CHAR CHARACTER SET utf8mb4)) END")
                            } else {
                                format!("CASE WHEN OCTET_LENGTH({n})>16777216 THEN '!' ELSE HEX({n}) END")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                );
                let mut stream = sqlx::query(&query).fetch(&mut db);
                let prefix = format!("INSERT INTO {quoted} ({}) VALUES ", fields.join(","));
                let mut batch = String::new();
                let mut batch_rows = 0u64;
                while let Some(row) = stream.try_next().await.map_err(fail)? {
                    c.check()?;
                    let mut values = Vec::new();
                    for (i, column) in columns.iter().enumerate() {
                        let hex = row.try_get::<Option<String>, _>(i).map_err(fail)?;
                        let value = if let Some(hex) = hex {
                            if hex.len() > 32 * 1024 * 1024
                                || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                            {
                                return Err("export.builtin.limit".into());
                            }
                            let charset = column.try_get::<Option<String>, _>(2).map_err(fail)?;
                            if let Some(charset) = charset {
                                if !charset
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                                {
                                    return Err("export.builtin.objects".into());
                                }
                                format!("CONVERT(X'{hex}' USING {charset})")
                            } else if matches!(
                                column.get::<String, _>(1).as_str(),
                                "binary"
                                    | "varbinary"
                                    | "tinyblob"
                                    | "blob"
                                    | "mediumblob"
                                    | "longblob"
                                    | "bit"
                            ) {
                                format!("X'{hex}'")
                            } else {
                                format!("CONVERT(X'{hex}' USING utf8mb4)")
                            }
                        } else {
                            "NULL".into()
                        };
                        values.push(value);
                    }
                    let tuple = format!("({})", values.join(","));
                    if batch_rows > 0
                        && (batch_rows >= options.batch_size as u64
                            || prefix.len() + batch.len() + tuple.len() + 4 > 512 * 1024)
                    {
                        writeln!(
                            out,
                            "-- TurboDBNote batch rows: {batch_rows}\n{prefix}{batch};"
                        )
                        .map_err(io_error)?;
                        batch.clear();
                        batch_rows = 0;
                    }
                    if batch_rows > 0 {
                        batch.push(',');
                    }
                    batch.push_str(&tuple);
                    batch_rows += 1;
                    total_rows += 1;
                    if total_rows % 1000 == 0 {
                        notify(
                            tx,
                            Progress {
                                unit: Unit::Tables,
                                rows: total_rows,
                                completed: index as u64,
                                total: Some(tables.len() as u64),
                                ..Default::default()
                            },
                        );
                    }
                }
                if batch_rows > 0 {
                    writeln!(
                        out,
                        "-- TurboDBNote batch rows: {batch_rows}\n{prefix}{batch};"
                    )
                    .map_err(io_error)?;
                }
            }
            let after = sqlx::raw_sql(&format!("SHOW CREATE TABLE {quoted}"))
                .fetch_one(&mut db)
                .await
                .map_err(fail)?
                .try_get_unchecked::<String, _>(1)
                .map_err(fail)?;
            if super::super::comparison::mysql_definition_key(&ddl)
                != super::super::comparison::mysql_definition_key(&after)
            {
                return Err("export.builtin.changed".into());
            }
            notify(
                tx,
                Progress {
                    unit: Unit::Tables,
                    rows: total_rows,
                    completed: index as u64 + 1,
                    total: Some(tables.len() as u64),
                    ..Default::default()
                },
            );
        }
        sqlx::raw_sql("ROLLBACK")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        writeln!(out, "SET FOREIGN_KEY_CHECKS=@TDBN_OLD_FK;\nSET time_zone=@TDBN_OLD_TZ;\nSET sql_mode=@TDBN_OLD_MODE;").map_err(io_error)?;
        out.flush().map_err(io_error)?;
        c.check()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers_and_diagnostics_do_not_leak_server_messages() {
        assert_eq!(id("a`b"), "`a``b`");
        let error = sqlx::Error::Protocol("sensitive payload".into());
        assert_eq!(fail(error), "export.builtin.failed");
    }
}
