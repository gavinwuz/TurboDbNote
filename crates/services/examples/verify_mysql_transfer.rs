//! Runs only against a caller-owned disposable localhost MySQL instance.
use sqlx::Connection;
use turbodbn_services::{
    DatabaseKind,
    database::transfer::{
        self, Contents, Control, Endpoint, Job, Mode, Options, SchemaMode, WriteMode,
    },
    mysql::{Profile, TlsMode},
};
fn endpoint(port: u16, db: &str) -> Endpoint {
    Endpoint {
        profile: Profile {
            kind: DatabaseKind::MySql,
            host: "127.0.0.1".into(),
            port,
            user: "root".into(),
            database: db.into(),
            tls: TlsMode::Disabled,
            charset: "utf8mb4".into(),
            ..Default::default()
        },
        password: String::new(),
    }
}
fn sql(port: u16, sql: &str) -> i64 {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let options = sqlx::mysql::MySqlConnectOptions::new()
                .host("127.0.0.1")
                .port(port)
                .username("root")
                .ssl_mode(sqlx::mysql::MySqlSslMode::Disabled);
            let mut db = sqlx::MySqlConnection::connect_with(&options).await.unwrap();
            sqlx::raw_sql(sql)
                .execute(&mut db)
                .await
                .unwrap_or_else(|error| {
                    let code = error
                        .as_database_error()
                        .and_then(|e| e.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>())
                        .map(|e| e.number())
                        .unwrap_or(0);
                    panic!("owned fixture SQL failed (code {code})")
                });
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM sync_b.items")
                .fetch_one(&mut db)
                .await
                .unwrap_or(0)
        })
}
fn run(port: u16, mode: SchemaMode, risky: bool) -> Result<(), String> {
    let source = endpoint(port, "sync_a");
    let target = endpoint(port, "sync_b");
    let c = Control::default();
    let mut options = Options {
        schema_mode: mode,
        allow_risky_schema: risky,
        write_mode: if mode == SchemaMode::Rebuild {
            WriteMode::Append
        } else {
            WriteMode::Upsert
        },
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    let plan =
        transfer::mysql_transfer_plan(&source, &target, Mode::ImportConnection, "", &options, &c)?;
    if !risky && mode == SchemaMode::Synchronize {
        assert!(plan.blocked);
    }
    if risky && mode == SchemaMode::Synchronize {
        let sql = &plan.steps.iter().find(|s| s.table == "items").unwrap().sql;
        assert!(
            sql.find("DROP INDEX `idx_obsolete`").unwrap()
                < sql.find("DROP COLUMN `obsolete`").unwrap()
        );
        assert!(
            sql.find("ADD COLUMN `score`").unwrap() < sql.find("CREATE INDEX `idx_score`").unwrap()
        );
    }

    options.native_plan = Some(plan);
    let (tx, _) = async_channel::bounded(1000);
    Job {
        mode: Mode::ImportConnection,
        source,
        target: Some(target),
        database: String::new(),
        file: Default::default(),
        contents: Contents {
            schema: true,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(c), &tx)
}
fn main() {
    let port = std::env::args().nth(1).unwrap().parse().unwrap();
    sql(
        port,
        "CREATE DATABASE sync_a CHARACTER SET utf8mb4; CREATE DATABASE sync_b CHARACTER SET utf8mb4; CREATE TABLE sync_a.items(id INT PRIMARY KEY AUTO_INCREMENT,name VARCHAR(50),score INT,INDEX idx_name(name),INDEX idx_score(score)) ENGINE=InnoDB;INSERT INTO sync_a.items VALUES(1,'sample',10),(2,'second',20)",
    );
    run(port, SchemaMode::CreateMissing, false).expect("create-missing transfer failed");
    sql(port, "ALTER TABLE sync_b.items AUTO_INCREMENT=500");
    run(port, SchemaMode::CreateMissing, false)
        .expect("matching existing target must remain usable");
    assert_eq!(sql(port, "SELECT 1"), 2);
    sql(
        port,
        "DROP TABLE sync_b.items;CREATE TABLE sync_b.items(id INT PRIMARY KEY,name VARCHAR(50),obsolete INT,INDEX idx_obsolete(obsolete)) ENGINE=InnoDB",
    );
    assert!(run(port, SchemaMode::CreateMissing, false).is_err());
    assert!(run(port, SchemaMode::Synchronize, false).is_err());
    run(port, SchemaMode::Synchronize, true).expect("schema-sync transfer failed");
    assert_eq!(sql(port, "SELECT 1"), 2);
    sql(
        port,
        "DROP TABLE sync_b.items;CREATE TABLE sync_b.items(id INT PRIMARY KEY) ENGINE=InnoDB;INSERT INTO sync_b.items VALUES(999)",
    );
    run(port, SchemaMode::Rebuild, false).expect("rebuild failed");
    assert_eq!(sql(port, "SELECT 1"), 2);
    let c = Control::default();
    let source = endpoint(port, "sync_a");
    let target = endpoint(port, "sync_b");
    let (tx, _) = async_channel::bounded(1000);
    let options = Options {
        views: false,
        triggers: false,
        routines: false,
        events: false,
        write_mode: WriteMode::Upsert,
        ..Default::default()
    };
    Job {
        mode: Mode::ImportConnection,
        source,
        target: Some(target),
        database: String::new(),
        file: Default::default(),
        contents: Contents {
            schema: false,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(c), &tx)
    .expect("data-only upsert failed");
    assert_eq!(sql(port, "SELECT 1"), 2);

    let source = endpoint(port, "sync_a");
    let target = endpoint(port, "sync_b");
    let c = Control::default();
    let mut options = Options {
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    options.native_plan = Some(
        transfer::mysql_transfer_plan(&source, &target, Mode::Copy, "sync_copy", &options, &c)
            .unwrap(),
    );
    Job {
        mode: Mode::Copy,
        source,
        target: Some(target),
        database: "sync_copy".into(),
        file: Default::default(),
        contents: Contents {
            schema: true,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(c), &tx)
    .expect("copy-new failed");

    sql(
        port,
        "CREATE TABLE sync_a.z_parent(id INT PRIMARY KEY) ENGINE=InnoDB;CREATE TABLE sync_a.a_child(id INT PRIMARY KEY,parent_id INT,FOREIGN KEY(parent_id) REFERENCES z_parent(id)) ENGINE=InnoDB;INSERT INTO sync_a.z_parent VALUES(1);INSERT INTO sync_a.a_child VALUES(1,1)",
    );
    let source = endpoint(port, "sync_a");
    let target = endpoint(port, "sync_b");
    let c = Control::default();
    let mut options = Options {
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    let plan =
        transfer::mysql_transfer_plan(&source, &target, Mode::Copy, "sync_fk_copy", &options, &c)
            .unwrap();
    assert!(
        plan.steps
            .iter()
            .position(|s| s.table == "z_parent")
            .unwrap()
            < plan
                .steps
                .iter()
                .position(|s| s.table == "a_child")
                .unwrap()
    );
    options.native_plan = Some(plan);
    Job {
        mode: Mode::Copy,
        source,
        target: Some(target),
        database: "sync_fk_copy".into(),
        file: Default::default(),
        contents: Contents {
            schema: true,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(c), &tx)
    .expect("foreign-key ordered copy failed");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.sql");
    std::fs::write(&file,"SET @sync_sql='INSERT INTO items(id,name,score) VALUES(3,CHAR(99),30)'; PREPARE transfer_stmt FROM @sync_sql; EXECUTE transfer_stmt; DEALLOCATE PREPARE transfer_stmt;").unwrap();
    let import = |file: std::path::PathBuf| {
        Job {
            mode: Mode::ImportFile,
            source: endpoint(port, "sync_b"),
            target: Some(endpoint(port, "sync_b")),
            database: String::new(),
            file,
            contents: Contents {
                schema: true,
                data: true,
            },
            options: Options::default(),
        }
        .run(std::sync::Arc::new(Control::default()), &tx)
    };
    import(file.clone()).expect("same-session dynamic SQL file import failed");
    assert_eq!(sql(port, "SELECT 1"), 3);
    std::fs::write(
        &file,
        "START TRANSACTION; INSERT INTO items VALUES(9,'rollback',90);",
    )
    .unwrap();
    assert!(import(file.clone()).is_err());
    assert_eq!(sql(port, "SELECT 1"), 3);
    std::fs::write(
        &file,
        "INSERT INTO items VALUES(10,'blocked',100); SOURCE missing.sql;",
    )
    .unwrap();
    assert!(import(file.clone()).is_err());
    assert_eq!(sql(port, "SELECT 1"), 3);
    std::fs::write(
        &file,
        "INSERT INTO items VALUES(10,'blocked',100); SET SESSION sql_mode='NO_BACKSLASH_ESCAPES';",
    )
    .unwrap();
    assert_eq!(import(file), Err("script.error.mode".into()));
    assert_eq!(sql(port, "SELECT 1"), 3);

    sql(
        port,
        "TRUNCATE TABLE sync_b.items;INSERT INTO sync_b.items VALUES(2,'existing',2)",
    );
    let (failure_tx, failure_rx) = async_channel::bounded(1000);
    let options = Options {
        batch_size: 1,
        tables: Some(vec!["items".into()]),
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    let failed = Job {
        mode: Mode::ImportConnection,
        source: endpoint(port, "sync_a"),
        target: Some(endpoint(port, "sync_b")),
        database: String::new(),
        file: Default::default(),
        contents: Contents {
            schema: false,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(Control::default()), &failure_tx);
    assert!(failed.is_err());
    assert_eq!(sql(port, "SELECT 1"), 1);
    let mut began_inserting = false;
    while let Ok(event) = failure_rx.try_recv() {
        if let transfer::Event::Progress(p) = event
            && p.importing
            && p.rows == 1
        {
            began_inserting = true;
        }
    }
    assert!(
        began_inserting,
        "fixture must reach a write before the duplicate-key failure"
    );

    sql(
        port,
        "CREATE USER 'sync_limited'@'127.0.0.1';GRANT SELECT,DROP ON sync_b.* TO 'sync_limited'@'127.0.0.1'",
    );
    let source = endpoint(port, "sync_a");
    let mut limited = endpoint(port, "sync_b");
    limited.profile.user = "sync_limited".into();
    let options = Options {
        schema_mode: SchemaMode::Rebuild,
        tables: Some(vec!["items".into()]),
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    let denied = transfer::mysql_transfer_plan(
        &source,
        &limited,
        Mode::ImportConnection,
        "",
        &options,
        &Control::default(),
    )
    .err()
    .expect("rebuild with missing CREATE/INSERT must be rejected");
    assert_eq!(denied, "transfer.native.permissions");
    assert_eq!(sql(port, "SELECT 1"), 1);

    sql(
        port,
        "ALTER TABLE sync_b.items ADD COLUMN local_note VARCHAR(20) NULL DEFAULT 'keep-new';UPDATE sync_b.items SET local_note='keep-existing'",
    );
    let options = Options {
        tables: Some(vec!["items".into()]),
        write_mode: WriteMode::Upsert,
        views: false,
        triggers: false,
        routines: false,
        events: false,
        ..Default::default()
    };
    Job {
        mode: Mode::ImportConnection,
        source: endpoint(port, "sync_a"),
        target: Some(endpoint(port, "sync_b")),
        database: String::new(),
        file: Default::default(),
        contents: Contents {
            schema: false,
            data: true,
        },
        options,
    }
    .run(std::sync::Arc::new(Control::default()), &tx)
    .expect("optional target-column mapping failed");
    sql(
        port,
        "CREATE TEMPORARY TABLE sync_b.preservation_probe(value INT NOT NULL);INSERT INTO sync_b.preservation_probe SELECT IF((SELECT local_note FROM sync_b.items WHERE id=2)='keep-existing' AND (SELECT local_note FROM sync_b.items WHERE id=1)='keep-new',1,NULL)",
    );
    assert_eq!(sql(port, "SELECT 1"), 2);
    println!(
        "PASS owned MySQL transfer: create, mismatch rejection, risky-change rejection, schema sync, rebuild, data-only upsert, copy-new, same-session file import, rollback and client-directive rejection"
    );
}
