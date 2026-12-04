//! Protocol-based MySQL transfers. Stage all source data before any target mutation.
use super::mysql_builtin::{connect, id, run};
fn fail(error: sqlx::Error) -> String {
    super::mysql_builtin::fail(error).replace("export.builtin.failed", "transfer.native.failed")
}
use super::*;
use futures_util::TryStreamExt;
use sqlx::Row;
fn same_plan(a: &NativePlan, b: &NativePlan) -> bool {
    let key = super::super::comparison::mysql_definition_key;
    a.source == b.source
        && a.target == b.target
        && a.blocked == b.blocked
        && a.steps.len() == b.steps.len()
        && a.steps.iter().zip(&b.steps).all(|(a, b)| {
            a.table == b.table
                && key(&a.source_ddl) == key(&b.source_ddl)
                && a.target_ddl.as_ref().map(|s| key(s)) == b.target_ddl.as_ref().map(|s| key(s))
                && key(&a.sql) == key(&b.sql)
        })
}
fn scope(e: &Endpoint, database: &str) -> String {
    format!("{}:{database}", e.profile.id)
}
pub(super) fn query(e: &Endpoint, sql: &str) -> Result<String, String> {
    let control = Control::default();
    run(e, &control, async {
        let mut db = connect(e).await?;
        let mut rows = sqlx::raw_sql(sql).fetch(&mut db);
        let mut output = String::new();
        while let Some(row) = rows.try_next().await.map_err(fail)? {
            let mut values = Vec::new();
            for i in 0..row.len() {
                values.push(
                    row.try_get_unchecked::<Option<String>, _>(i)
                        .map_err(fail)?
                        .unwrap_or_else(|| "NULL".into()),
                );
            }
            output.push_str(&values.join("\t"));
            output.push('\n');
            if output.len() > 32 * 1024 * 1024 {
                return Err("transfer.native.limit".into());
            }
        }
        Ok(output)
    })
}
pub(super) fn preflight(
    source: &Endpoint,
    target: Option<&Endpoint>,
    mode: Mode,
    new_database: &str,
    c: &Control,
) -> Result<String, String> {
    c.check()?;
    if mode != Mode::ImportFile {
        super::mysql_builtin::preflight(source, c)?;
    }
    if let Some(target) = target {
        if target.profile.mysql_raw_gbk {
            return Err("mysql.gbk.transfer_disabled".into());
        }
        super::mysql_builtin::preflight(target, c)?;
        if mode != Mode::ImportFile {
            let version = query(source, "SELECT VERSION()")?;
            let target_version = query(target, "SELECT VERSION()")?;
            let from = version.to_ascii_uppercase();
            let to = target_version.to_ascii_uppercase();
            if from.contains("TIDB")
                || to.contains("TIDB")
                || from.contains("MARIADB") != to.contains("MARIADB")
            {
                return Err("transfer.native.family".into());
            }
            super::super::mysql_script_version::check(
                &format!("-- Server version {}", version.trim()),
                target_version.trim(),
            )?;
        }
        if mode == Mode::ImportConnection
            && source
                .profile
                .database
                .eq_ignore_ascii_case(&target.profile.database)
        {
            let from = query(source, "SELECT @@server_uuid")?;
            let to = query(target, "SELECT @@server_uuid")?;
            if from == to {
                return Err("transfer.native.same".into());
            }
        }
        if mode == Mode::Copy {
            crate::database::validate_name(DatabaseKind::MySql, new_database)?;
            if query(target, "SHOW DATABASES")?
                .lines()
                .any(|db| db.eq_ignore_ascii_case(new_database))
            {
                return Err("transfer.native.exists".into());
            }
        }
    }
    Ok("utf8mb4".into())
}
fn schema(
    e: &Endpoint,
    name: &str,
    c: &Control,
) -> Result<super::super::workbench::Schema, String> {
    use super::super::{
        OperationKind, OperationResult,
        workbench::{Action, Object, Reply, Request},
    };
    let object = Object {
        schema: String::new(),
        name: name.into(),
        kind: "table".into(),
        comment: String::new(),
        parent: String::new(),
    };
    let result = service_operation(
        e,
        OperationKind::Workbench(Box::new(Request {
            database: e.profile.database.clone(),
            action: Action::Describe(object),
        })),
        c,
    )?;
    if let OperationResult::Workbench(reply) = result
        && let Reply::Schema(schema) = *reply
    {
        Ok(schema)
    } else {
        Err("transfer.native.schema".into())
    }
}
fn names(e: &Endpoint, database: &str) -> Result<Vec<String>, String> {
    let c = Control::default();
    run(e, &c, async {
        let mut db = connect(e).await?;
        let rows=sqlx::query("SELECT TABLE_NAME FROM information_schema.TABLES WHERE BINARY TABLE_SCHEMA=BINARY IF(?=1,DATABASE(),?) AND TABLE_TYPE='BASE TABLE' ORDER BY TABLE_NAME LIMIT 20001").bind(database==e.profile.database).bind(database).fetch_all(&mut db).await.map_err(fail)?;
        if rows.len() > 20000 {
            return Err("transfer.native.limit".into());
        }
        rows.iter()
            .map(|r| r.try_get_unchecked::<String, _>(0).map_err(fail))
            .collect()
    })
}
#[derive(Clone, PartialEq, Eq)]
struct DataColumn {
    name: String,
    kind: String,
    charset: Option<String>,
    collation: Option<String>,
    primary: bool,
    optional: bool,
    generated: bool,
}
fn data_columns(e: &Endpoint, table: &str, c: &Control) -> Result<Vec<DataColumn>, String> {
    run(e, c, async {
        let mut db = connect(e).await?;
        data_columns_on(&mut db, table).await
    })
}
async fn data_columns_on(
    db: &mut sqlx::MySqlConnection,
    table: &str,
) -> Result<Vec<DataColumn>, String> {
    let columns = read_data_columns(db, table).await?;
    if columns.is_empty() {
        return Err("transfer.native.schema".into());
    }
    Ok(columns)
}

async fn read_data_columns(
    db: &mut sqlx::MySqlConnection,
    table: &str,
) -> Result<Vec<DataColumn>, String> {
    let rows=sqlx::query("SELECT COLUMN_NAME,COLUMN_TYPE,CHARACTER_SET_NAME,COLLATION_NAME,CAST(COLUMN_KEY AS CHAR CHARACTER SET utf8mb4),CAST(IS_NULLABLE AS CHAR CHARACTER SET utf8mb4),COLUMN_DEFAULT,EXTRA FROM information_schema.COLUMNS WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND BINARY TABLE_NAME=BINARY ? ORDER BY ORDINAL_POSITION LIMIT 2001").bind(table).fetch_all(&mut *db).await.map_err(fail)?;
    if rows.len() > 2000 {
        return Err("transfer.native.schema".into());
    }
    rows.iter()
        .map(|r| {
            let extra = r.try_get_unchecked::<String, _>(7).map_err(fail)?;
            let generated =
                extra.contains("STORED GENERATED") || extra.contains("VIRTUAL GENERATED");
            Ok(DataColumn {
                name: r.try_get_unchecked(0).map_err(fail)?,
                kind: r.try_get_unchecked(1).map_err(fail)?,
                charset: r.try_get_unchecked(2).map_err(fail)?,
                collation: r.try_get_unchecked(3).map_err(fail)?,
                primary: r.try_get_unchecked::<String, _>(4).map_err(fail)? == "PRI",
                optional: generated
                    || extra.contains("auto_increment")
                    || r.try_get_unchecked::<String, _>(5).map_err(fail)? == "YES"
                    || r.try_get_unchecked::<Option<String>, _>(6)
                        .map_err(fail)?
                        .is_some(),
                generated,
            })
        })
        .collect()
}
type DataSnapshot = std::collections::BTreeMap<String, Vec<DataColumn>>;
fn capture_columns(
    source: &Endpoint,
    tables: &[String],
    c: &Control,
) -> Result<DataSnapshot, String> {
    let mut result = DataSnapshot::new();
    let mut size = 0;
    for table in tables {
        c.check()?;
        let columns = data_columns(source, table, c)?;
        size += columns
            .iter()
            .map(|c| {
                c.name.len()
                    + c.kind.len()
                    + c.charset.as_ref().map_or(0, String::len)
                    + c.collation.as_ref().map_or(0, String::len)
                    + 64
            })
            .sum::<usize>();
        if size > 2 * 1024 * 1024 {
            return Err("transfer.native.limit".into());
        }
        result.insert(table.clone(), columns);
    }
    Ok(result)
}
fn mapping(from: &[DataColumn], to: &[DataColumn], mode: WriteMode) -> Result<(), String> {
    let writable = from.iter().filter(|c| !c.generated).collect::<Vec<_>>();
    if writable.iter().any(|c| {
        to.iter().find(|r| r.name == c.name).is_none_or(|r| {
            r.generated || r.kind != c.kind || r.charset != c.charset || r.collation != c.collation
        })
    }) || to
        .iter()
        .any(|c| !writable.iter().any(|s| s.name == c.name) && !c.optional)
    {
        return Err("transfer.native.mismatch".into());
    }
    if mode == WriteMode::Upsert {
        let source_pk = from
            .iter()
            .filter(|c| c.primary)
            .map(|c| &c.name)
            .collect::<std::collections::BTreeSet<_>>();
        let target_pk = to
            .iter()
            .filter(|c| c.primary)
            .map(|c| &c.name)
            .collect::<std::collections::BTreeSet<_>>();
        if source_pk.is_empty() || source_pk != target_pk {
            return Err("transfer.native.primary".into());
        }
    }
    Ok(())
}
pub(super) fn has_secondary_unique_key(endpoint: &Endpoint, table: &str) -> Result<bool, String> {
    let literal = crate::database::workbench::literal_for(DatabaseKind::MySql, table);
    query(endpoint, &format!("SELECT COUNT(*) FROM information_schema.STATISTICS WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND BINARY TABLE_NAME=BINARY {literal} AND NON_UNIQUE=0 AND BINARY INDEX_NAME<>BINARY 'PRIMARY'"))
        .map(|count| count.trim() != "0")
}

pub(super) fn upsert_issue(
    source: &Endpoint,
    target: &Endpoint,
    table: &str,
    schema_mode: Option<SchemaMode>,
    c: &Control,
) -> Result<Option<super::UpsertIssue>, String> {
    use super::UpsertIssue;
    let from = data_columns(source, table, c)?;
    if !from.iter().any(|column| column.primary) {
        return Ok(Some(UpsertIssue::SourcePrimary));
    }
    let checked = if schema_mode == Some(SchemaMode::Synchronize) {
        source
    } else {
        let to = run(target, c, async {
            let mut db = connect(target).await?;
            read_data_columns(&mut db, table).await
        })?;
        if to.is_empty() {
            if schema_mode != Some(SchemaMode::CreateMissing) {
                return Ok(Some(UpsertIssue::TargetMissing));
            }
            source
        } else {
            if mapping(&from, &to, WriteMode::Upsert).is_err() {
                return Ok(Some(UpsertIssue::Mismatch));
            }
            target
        }
    };
    Ok(has_secondary_unique_key(checked, table)?.then_some(UpsertIssue::SecondaryUnique))
}

pub(super) fn validate_data(
    source: &Endpoint,
    target: &Endpoint,
    options: &Options,
    c: &Control,
) -> Result<Vec<String>, String> {
    let available = names(source, &source.profile.database)?;
    let selected = options.tables.clone().unwrap_or(available.clone());
    if selected.is_empty()
        || selected.len() > 2000
        || selected
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != selected.len()
        || selected.iter().any(|n| !available.contains(n))
    {
        return Err("transfer.native.tables".into());
    }
    for table in &selected {
        c.check()?;
        let from = data_columns(source, table, c)?;
        let to = data_columns(target, table, c)?;
        mapping(&from, &to, options.write_mode)?;
        if options.write_mode == WriteMode::Upsert && has_secondary_unique_key(target, table)? {
            return Err("transfer.native.primary".into());
        }
    }
    Ok(selected)
}
fn rebuild_permissions(
    target: &Endpoint,
    db: &str,
    table: &str,
    c: &Control,
) -> Result<(), String> {
    use super::super::{
        OperationKind, OperationResult,
        workbench::{Action, Reply, Request},
    };
    let identity = query(target, "SELECT CURRENT_USER()")?;
    let canonical = query(target, "SELECT DATABASE()")?;
    let db = if db == target.profile.database {
        canonical.trim()
    } else {
        db
    };
    let (user, host) = identity
        .trim()
        .rsplit_once('@')
        .ok_or("transfer.native.permissions")?;
    let result = service_operation(
        target,
        OperationKind::Workbench(Box::new(Request {
            database: target.profile.database.clone(),
            action: Action::AccountGrants {
                user: user.into(),
                host: host.into(),
            },
        })),
        c,
    )?;
    let OperationResult::Workbench(reply) = result else {
        return Err("transfer.native.permissions".into());
    };
    let Reply::AccountGrants(grants) = *reply else {
        return Err("transfer.native.permissions".into());
    };
    for required in ["DROP", "CREATE", "INSERT"] {
        if !grants.iter().any(|grant| {
            grant.privilege.eq_ignore_ascii_case(required)
                && (grant.scope == "global"
                    || (grant.database == db
                        && (grant.scope == "database"
                            || grant.scope == "table" && grant.object == table)))
        }) {
            return Err("transfer.native.permissions".into());
        }
    }
    Ok(())
}
fn order_steps(
    source: &Endpoint,
    target_names: &[String],
    steps: &mut Vec<NativeStep>,
    c: &Control,
) -> Result<(), String> {
    let canonical = query(source, "SELECT DATABASE()")?;
    let rows = query(
        source,
        "SELECT DISTINCT TABLE_NAME,REFERENCED_TABLE_SCHEMA,REFERENCED_TABLE_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND REFERENCED_TABLE_NAME IS NOT NULL LIMIT 20001",
    )?;
    if rows.lines().count() >= 20001 {
        return Err("transfer.native.limit".into());
    }
    let selected = steps
        .iter()
        .map(|s| s.table.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut edges = std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for line in rows.lines() {
        c.check()?;
        let values = line.split('\t').collect::<Vec<_>>();
        if values.len() != 3 {
            return Err("transfer.native.dependencies".into());
        }
        if !selected.contains(values[0]) {
            continue;
        }
        if values[1] != canonical.trim() {
            return Err("transfer.native.dependencies".into());
        }
        if values[0] == values[2] {
            continue;
        }
        if !selected.contains(values[2]) {
            if target_names.iter().any(|n| n == values[2]) {
                continue;
            }
            return Err("transfer.native.dependencies".into());
        }
        edges
            .entry(values[0].into())
            .or_default()
            .insert(values[2].into());
    }
    let mut pending = std::mem::take(steps);
    let mut done = std::collections::BTreeSet::new();
    while !pending.is_empty() {
        let Some(index) = pending.iter().position(|s| {
            edges
                .get(&s.table)
                .is_none_or(|deps| deps.iter().all(|d| done.contains(d)))
        }) else {
            return Err("transfer.native.dependencies".into());
        };
        let step = pending.remove(index);
        done.insert(step.table.clone());
        steps.push(step);
    }
    Ok(())
}
fn migration_statements(sql: &str) -> Result<Vec<String>, String> {
    Ok(super::super::mysql_restore::statements(sql)?
        .into_iter()
        .filter_map(|statement| {
            let offset = crate::sql_script::leading_code_offset(
                &statement,
                turbodbn_core::notebook::SqlDialect::MySql,
            );
            let code = statement[offset..].trim();
            if code.is_empty() {
                None
            } else {
                Some(code.to_string())
            }
        })
        .collect())
}
fn risky(sql: &str) -> bool {
    super::super::mysql_restore::statements(sql).map_or(true, |statements| {
        statements.iter().any(|statement| {
            let offset = crate::sql_script::leading_code_offset(
                statement,
                turbodbn_core::notebook::SqlDialect::MySql,
            );
            let words = statement[offset..].to_ascii_uppercase();
            [
                "DROP ",
                "MODIFY ",
                "CHANGE ",
                "PRIMARY KEY",
                "UNIQUE",
                "NOT NULL",
            ]
            .iter()
            .any(|s| words.contains(s))
        })
    })
}
/// Freeze source/target structure and migration SQL for the existing confirmation UI.
pub fn plan(
    source: &Endpoint,
    target: &Endpoint,
    mode: Mode,
    new_database: &str,
    options: &Options,
    c: &Control,
) -> Result<NativePlan, String> {
    preflight(source, Some(target), mode, new_database, c)?;
    let target_db = if mode == Mode::Copy {
        new_database
    } else {
        &target.profile.database
    };
    let available = names(source, &source.profile.database)?;
    if options.views && options.tables.is_none() && query(source,"SELECT COUNT(*) FROM information_schema.TABLES WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND TABLE_TYPE='VIEW'")?.trim()!="0" {return Err("export.builtin.objects".into());}

    let selected = options.tables.clone().unwrap_or_else(|| available.clone());
    if selected.is_empty()
        || selected
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != selected.len()
        || selected.len() > 2000
        || selected.iter().any(|name| !available.contains(name))
    {
        return Err("transfer.native.tables".into());
    }
    let target_names = names(target, target_db)?;
    let mut target_scope = Endpoint {
        profile: target.profile.clone(),
        password: target.password.clone(),
    };
    target_scope.profile.database = target_db.into();
    let mut steps = Vec::new();
    let mut blocked = false;
    let mut sql_bytes = 0;
    for table in selected {
        c.check()?;
        let desired = schema(source, &table, c)?;
        if options.write_mode == WriteMode::Upsert {
            if !desired.columns.iter().any(|col| col.primary) {
                return Err("transfer.native.primary".into());
            }
            if has_secondary_unique_key(source, &table)? {
                return Err("transfer.native.primary".into());
            }
        }

        let current = if target_names.contains(&table) {
            Some(schema(&target_scope, &table, c)?)
        } else {
            None
        };
        let sql = match (&current, options.schema_mode) {
            (None, _) => desired.ddl.clone() + ";",
            (Some(existing), SchemaMode::Rebuild) => {
                if !existing.foreign_keys.values.is_empty()
                    || !desired.foreign_keys.values.is_empty()
                {
                    return Err("transfer.native.references".into());
                }
                rebuild_permissions(target, target_db, &table, c)?;
                // Do not disable FK checks to bypass references from unselected tables.
                let lit = crate::database::workbench::literal_for(DatabaseKind::MySql, &table);
                let db = crate::database::workbench::literal_for(DatabaseKind::MySql, target_db);
                if query(target,&format!("SELECT COUNT(*) FROM information_schema.KEY_COLUMN_USAGE WHERE BINARY REFERENCED_TABLE_SCHEMA=BINARY {db} AND BINARY REFERENCED_TABLE_NAME=BINARY {lit}"))?.trim()!="0" {return Err("transfer.native.references".into());}
                format!("DROP TABLE {};\n{};", id(&table), desired.ddl)
            }
            (Some(current), SchemaMode::Synchronize) => {
                let object = crate::database::workbench::Object {
                    schema: String::new(),
                    name: table.clone(),
                    kind: "table".into(),
                    comment: String::new(),
                    parent: String::new(),
                };
                let draft = crate::database::comparison::sync_ddl_with_policy(
                    DatabaseKind::MySql,
                    target_db,
                    &object,
                    current,
                    &desired,
                    true,
                )?;
                if draft.incomplete {
                    return Err("transfer.native.incomplete".into());
                }
                let statements = migration_statements(&draft.sql)?;
                let sql = if statements.is_empty() {
                    String::new()
                } else {
                    statements.join(";\n") + ";"
                };
                if risky(&sql) && !options.allow_risky_schema {
                    blocked = true;
                }
                sql
            }
            (Some(current), SchemaMode::CreateMissing) => {
                let object = crate::database::workbench::Object {
                    schema: String::new(),
                    name: table.clone(),
                    kind: "table".into(),
                    comment: String::new(),
                    parent: String::new(),
                };
                let draft = crate::database::comparison::sync_ddl(
                    DatabaseKind::MySql,
                    target_db,
                    &object,
                    current,
                    &desired,
                )?;
                if draft.incomplete || !migration_statements(&draft.sql)?.is_empty() {
                    return Err("transfer.native.mismatch".into());
                }
                String::new()
            }
        };
        sql_bytes +=
            sql.len() + desired.ddl.len() + current.as_ref().map(|s| s.ddl.len()).unwrap_or(0);
        if sql_bytes > 2 * 1024 * 1024 {
            return Err("transfer.native.limit".into());
        }
        steps.push(NativeStep {
            table,
            source_ddl: desired.ddl,
            target_ddl: current.map(|s| s.ddl),
            sql,
        });
    }
    order_steps(source, &target_names, &mut steps, c)?;
    Ok(NativePlan {
        source: scope(source, &source.profile.database),
        target: scope(target, target_db),
        steps,
        blocked,
    })
}
fn frozen_script(path: &Path, c: &Control) -> Result<crate::sql_script::Prepared, String> {
    let directory = tempfile::tempdir().map_err(io_error)?;
    let file = directory.path().join("input.sql");
    std::fs::copy(path, &file).map_err(io_error)?;
    crate::sql_script::prepare(
        &file,
        turbodbn_core::notebook::SqlDialect::MySql,
        &c.cancelled,
        |_, _| {},
    )
}
pub(super) fn import_file(
    target: &Endpoint,
    path: &Path,
    c: &Control,
    tx: &async_channel::Sender<Event>,
) -> Result<(), String> {
    let prepared = frozen_script(path, c)?;
    let mut reader = prepared.reader()?;
    // Validate every client-only directive before executing anything.
    for number in 0..prepared.script.statements {
        c.check()?;
        let sql = reader.raw_statement(number)?;
        let start = crate::sql_script::leading_code_offset(
            &sql,
            turbodbn_core::notebook::SqlDialect::MySql,
        );
        let code = sql[start..].trim_start().to_ascii_uppercase();
        let upper = sql.to_ascii_uppercase();
        if (code.starts_with("SET ") || code.starts_with("/*!"))
            && upper.contains("SQL_MODE")
            && (upper.contains("NO_BACKSLASH_ESCAPES") || upper.contains("ANSI_QUOTES"))
        {
            return Err("script.error.mode".into());
        }
        if [
            "SOURCE ",
            "SYSTEM ",
            "CONNECT ",
            "LOAD DATA",
            "LOAD XML",
            "\\",
        ]
        .iter()
        .any(|prefix| code.starts_with(prefix))
        {
            return Err("transfer.native.directive".into());
        }
    }
    let header = if prepared.script.statements > 0 {
        reader
            .raw_statement(0)?
            .chars()
            .take(65536)
            .collect::<String>()
    } else {
        String::new()
    };
    let version = query(target, "SELECT VERSION()")?;
    super::super::mysql_script_version::check(&header, version.trim())?;
    run(target, c, async {
        let mut db = connect(target).await?;
        for number in 0..prepared.script.statements {
            c.check()?;
            let sql = reader.raw_statement(number)?;
            sqlx::raw_sql(&sql).execute(&mut db).await.map_err(fail)?;
            let upper = sql.to_ascii_uppercase();
            if upper.contains("SQL_MODE") || upper.contains("EXECUTE") || upper.contains("CALL") {
                super::mysql_builtin::ensure_mode(&mut db).await?;
            }
            notify(
                tx,
                Progress {
                    completed: number + 1,
                    total: Some(prepared.script.statements),
                    importing: true,
                    ..Default::default()
                },
            );
        }
        // SET TRANSACTION is rejected with 1568 while a transaction is active.
        // This probes the owned session without committing script writes or requiring PROCESS.
        if let Err(error) = sqlx::raw_sql("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
            .execute(&mut db)
            .await
        {
            let active = error
                .as_database_error()
                .and_then(|e| e.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>())
                .is_some_and(|e| e.number() == 1568);
            if !active {
                return Err(fail(error));
            }
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut db)
                .await
                .map_err(fail)?;
            return Err("transfer.native.uncommitted".into());
        }
        Ok(())
    })
}
pub(super) fn transfer(
    mut job: Job,
    c: &Control,
    tx: &async_channel::Sender<Event>,
) -> Result<(), String> {
    c.check()?;
    if !job.contents.schema && !job.contents.data {
        return Err("请选择表结构或数据".into());
    }
    if job.mode == Mode::Copy && !job.contents.schema {
        return Err("复制到新库必须包含表结构".into());
    }
    let target = job.target.as_mut().ok_or("transfer.native.target")?;
    preflight(&job.source, Some(target), job.mode, &job.database, c)?;
    if !job.contents.schema {
        let selected = validate_data(&job.source, target, &job.options, c)?;
        let staged = tempfile::NamedTempFile::new().map_err(io_error)?;
        let mut data_options = job.options.clone();
        data_options.views = false;
        data_options.triggers = false;
        data_options.routines = false;
        data_options.events = false;
        let mut ordered = selected
            .into_iter()
            .map(|table| NativeStep {
                table,
                source_ddl: String::new(),
                target_ddl: None,
                sql: String::new(),
            })
            .collect::<Vec<_>>();
        order_steps(
            &job.source,
            &names(target, &target.profile.database)?,
            &mut ordered,
            c,
        )?;
        data_options.tables = Some(ordered.iter().map(|s| s.table.clone()).collect());
        reject_self_references(&job.source, data_options.tables.as_ref().unwrap())?;
        let captured = capture_columns(&job.source, data_options.tables.as_ref().unwrap(), c)?;
        super::mysql_builtin::export(
            &job.source,
            staged.path(),
            Contents {
                schema: false,
                data: true,
            },
            &data_options,
            c,
            tx,
        )?;
        let tables = data_options.tables.clone().unwrap();
        if capture_columns(&job.source, &tables, c)? != captured {
            return Err("transfer.native.changed".into());
        }
        return apply_data(
            target,
            staged.path(),
            &job.options,
            &tables,
            &captured,
            c,
            tx,
        );
    }
    let frozen = job
        .options
        .native_plan
        .clone()
        .ok_or("transfer.native.preview")?;
    let target_db = if job.mode == Mode::Copy {
        job.database.clone()
    } else {
        target.profile.database.clone()
    };
    if frozen.source != scope(&job.source, &job.source.profile.database)
        || frozen.target != scope(target, &target_db)
        || frozen.blocked
    {
        return Err("transfer.native.preview".into());
    }
    let current = plan(
        &job.source,
        target,
        job.mode,
        &job.database,
        &job.options,
        c,
    )?;
    if !same_plan(&current, &frozen) {
        return Err("transfer.native.changed".into());
    }
    let staged = tempfile::NamedTempFile::new().map_err(io_error)?;
    let mut ordered_options = job.options.clone();
    ordered_options.tables = Some(frozen.steps.iter().map(|s| s.table.clone()).collect());
    let captured = if job.contents.data {
        capture_columns(&job.source, ordered_options.tables.as_ref().unwrap(), c)?
    } else {
        DataSnapshot::new()
    };
    if job.contents.data {
        reject_self_references(&job.source, ordered_options.tables.as_ref().unwrap())?;
    }
    super::mysql_builtin::export(
        &job.source,
        staged.path(),
        job.contents,
        &ordered_options,
        c,
        tx,
    )?;
    let indexed = frozen_script(staged.path(), c)?;
    let mut indexed_reader = indexed.reader()?;
    for number in 0..indexed.script.statements {
        c.check()?;
        indexed_reader.raw_statement(number)?;
    }
    if job.contents.data
        && capture_columns(&job.source, ordered_options.tables.as_ref().unwrap(), c)? != captured
    {
        return Err("transfer.native.changed".into());
    }
    // Source data is fully staged; recheck all plans before the first target write.
    let current = plan(
        &job.source,
        target,
        job.mode,
        &job.database,
        &job.options,
        c,
    )?;
    if !same_plan(&current, &frozen) {
        return Err("transfer.native.changed".into());
    }
    c.check()?;
    if job.mode == Mode::Copy {
        let attrs = query(
            &job.source,
            "SELECT DEFAULT_CHARACTER_SET_NAME,DEFAULT_COLLATION_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME=DATABASE()",
        )?;
        let values = attrs.trim().split('\t').collect::<Vec<_>>();
        let collation = job
            .options
            .collation
            .as_deref()
            .unwrap_or_else(|| values.get(1).copied().unwrap_or(""));
        if values.len() != 2
            || [values[0], collation]
                .iter()
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        {
            return Err("transfer.native.schema".into());
        }
        query(
            target,
            &format!(
                "CREATE DATABASE {} CHARACTER SET {} COLLATE {}",
                id(&target_db),
                id(values[0]),
                id(collation)
            ),
        )?;
        target.profile.database = target_db.clone();
    }
    for step in &frozen.steps {
        c.check()?;
        for sql in migration_statements(&step.sql)? {
            c.check()?;
            run(target, c, async {
                let mut db = connect(target).await?;
                sqlx::raw_sql("SET FOREIGN_KEY_CHECKS=1")
                    .execute(&mut db)
                    .await
                    .map_err(fail)?;
                sqlx::raw_sql(&sql).execute(&mut db).await.map_err(fail)?;
                Ok(())
            })?;
        }
    }
    if job.contents.data {
        let tables = frozen
            .steps
            .iter()
            .map(|s| s.table.clone())
            .collect::<Vec<_>>();
        validate_data(&job.source, target, &job.options, c)?;
        apply_data(
            target,
            staged.path(),
            &job.options,
            &tables,
            &captured,
            c,
            tx,
        )
    } else {
        Ok(())
    }
}

fn reject_self_references(source: &Endpoint, tables: &[String]) -> Result<(), String> {
    for table in tables {
        let literal = crate::database::workbench::literal_for(DatabaseKind::MySql, table);
        if query(source,&format!("SELECT COUNT(*) FROM information_schema.KEY_COLUMN_USAGE WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND BINARY TABLE_NAME=BINARY {literal} AND BINARY REFERENCED_TABLE_SCHEMA=BINARY DATABASE() AND BINARY REFERENCED_TABLE_NAME=BINARY {literal}"))?.trim()!="0" {return Err("transfer.native.dependencies".into());}
    }
    Ok(())
}
fn apply_data(
    target: &Endpoint,
    path: &Path,
    options: &Options,
    tables: &[String],
    captured: &DataSnapshot,
    c: &Control,
    tx: &async_channel::Sender<Event>,
) -> Result<(), String> {
    let prepared = frozen_script(path, c)?;
    let mut reader = prepared.reader()?;
    for number in 0..prepared.script.statements {
        c.check()?;
        reader.raw_statement(number)?;
    }
    let mut suffixes = std::collections::BTreeMap::new();
    for table in tables {
        let shape = schema(target, table, c)?;
        if !crate::mysql::transactional_table_ddl(&shape.ddl) {
            return Err("transfer.native.engine".into());
        }

        if options.write_mode == WriteMode::Replace {
            let literal = crate::database::workbench::literal_for(DatabaseKind::MySql, table);
            if query(target,&format!("SELECT COUNT(*) FROM information_schema.KEY_COLUMN_USAGE WHERE BINARY REFERENCED_TABLE_SCHEMA=BINARY DATABASE() AND BINARY REFERENCED_TABLE_NAME=BINARY {literal}"))?.trim()!="0" {return Err("transfer.native.references".into());}
        }
        let columns = captured
            .get(table)
            .ok_or("transfer.native.changed")?
            .iter()
            .filter(|c| !c.generated)
            .map(|c| format!("{}=VALUES({})", id(&c.name), id(&c.name)))
            .collect::<Vec<_>>();
        suffixes.insert(format!("INSERT INTO {} (", id(table)), columns.join(","));
    }
    run(target, c, async {
        let mut db = connect(target).await?;
        sqlx::raw_sql("SET time_zone='+00:00'; SET SESSION sql_mode=CONCAT_WS(',',@@sql_mode,'STRICT_ALL_TABLES','NO_AUTO_VALUE_ON_ZERO')").execute(&mut db).await.map_err(fail)?;
        sqlx::raw_sql("START TRANSACTION")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        for table in tables {
            c.check()?;
            sqlx::raw_sql(&format!("SELECT * FROM {} LIMIT 0", id(table)))
                .execute(&mut db)
                .await
                .map_err(fail)?;
            let ddl = sqlx::raw_sql(&format!("SHOW CREATE TABLE {}", id(table)))
                .fetch_one(&mut db)
                .await
                .map_err(fail)?
                .try_get_unchecked::<String, _>(1)
                .map_err(fail)?;
            if !crate::mysql::transactional_table_ddl(&ddl) {
                return Err("transfer.native.engine".into());
            }
            let to = data_columns_on(&mut db, table).await?;
            mapping(
                captured.get(table).ok_or("transfer.native.changed")?,
                &to,
                options.write_mode,
            )?;
            if options.write_mode == WriteMode::Upsert {
                let competing:i64=sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.STATISTICS WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND BINARY TABLE_NAME=BINARY ? AND NON_UNIQUE=0 AND BINARY INDEX_NAME<>BINARY 'PRIMARY'").bind(table).fetch_one(&mut db).await.map_err(fail)?;
                if competing != 0 {
                    return Err("transfer.native.primary".into());
                }
            }
        }
        if options.write_mode == WriteMode::Replace {
            for table in tables {
                c.check()?;
                sqlx::raw_sql(&format!("DELETE FROM {}", id(table)))
                    .execute(&mut db)
                    .await
                    .map_err(fail)?;
            }
        }
        let mut count = 0;
        for number in 0..prepared.script.statements {
            c.check()?;
            let sql = reader.raw_statement(number)?;
            let offset = crate::sql_script::leading_code_offset(
                &sql,
                turbodbn_core::notebook::SqlDialect::MySql,
            );
            let batch_rows = sql[..offset]
                .lines()
                .find_map(|line| line.trim().strip_prefix("-- TurboDBNote batch rows: "))
                .and_then(|n| n.parse::<u64>().ok())
                .filter(|n| (1..=10000).contains(n))
                .unwrap_or(1);
            let mut sql = sql[offset..].trim().trim_end_matches(';').to_string();
            if !sql.starts_with("INSERT INTO ") {
                continue;
            }
            if options.write_mode == WriteMode::Upsert {
                let suffix = suffixes
                    .iter()
                    .find(|(prefix, _)| sql.starts_with(prefix.as_str()))
                    .map(|(_, s)| s)
                    .ok_or("transfer.native.changed")?;
                sql.push_str(" ON DUPLICATE KEY UPDATE ");
                sql.push_str(suffix);
            }
            sqlx::raw_sql(&sql).execute(&mut db).await.map_err(fail)?;
            count += batch_rows;
            notify(
                tx,
                Progress {
                    rows: count,
                    completed: number + 1,
                    total: Some(prepared.script.statements),
                    importing: true,
                    ..Default::default()
                },
            );
        }
        c.check()?;
        sqlx::raw_sql("COMMIT")
            .execute(&mut db)
            .await
            .map_err(fail)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_comments_do_not_make_safe_additions_destructive() {
        assert!(!risky(
            "-- DROP/MODIFY may lose data\nALTER TABLE `b`.`items` ADD COLUMN `extra` INT NULL;"
        ));
        assert!(risky("ALTER TABLE `b`.`items` DROP COLUMN `obsolete`;"));
        assert!(risky(
            "ALTER TABLE `b`.`items` ADD UNIQUE INDEX `u` (`name`);"
        ));
    }
}
