//! Caller-owned disposable localhost fixture only. Exports fixture_export; never initializes servers.
use turbodbn_services::{
    DatabaseKind,
    database::transfer::{Contents, Control, Endpoint, Job, Mode, Options},
    mysql::{Profile, TlsMode},
};
fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let port = args[1].parse().unwrap();
    let file = std::path::PathBuf::from(&args[2]);
    let mut p = Profile {
        host: "127.0.0.1".into(),
        port,
        user: "root".into(),
        database: "fixture_export".into(),
        kind: DatabaseKind::MySql,
        tls: TlsMode::Disabled,
        charset: "utf8mb4".into(),
        ..Default::default()
    };
    let (tx, _) = async_channel::bounded(1000);
    let mode = args.get(3).map(String::as_str).unwrap_or("export");
    if mode == "external" {
        let directory = std::path::Path::new(args.get(4).expect("client directory required"));
        turbodbn_services::database::transfer::validate_mysql_export_client(directory)
            .expect("client pair validation failed");
        p.export_client_directory = directory.display().to_string();
    }
    let control = std::sync::Arc::new(Control::default());
    if mode == "cancel" {
        control.cancel();
    }
    let output = file.clone();
    let result = Job {
        mode: Mode::Export,
        source: Endpoint {
            profile: p,
            password: String::new(),
        },
        target: None,
        database: String::new(),
        file,
        contents: Contents {
            schema: true,
            data: true,
        },
        options: Options {
            views: false,
            triggers: mode == "reject",
            routines: false,
            events: false,
            ..Default::default()
        },
    }
    .run(control, &tx);
    if mode == "cancel" || mode == "reject" {
        assert!(result.is_err());
        assert!(!output.exists());
        println!("PASS: rejected/cancelled export does not publish output");
        return;
    }
    result.expect("owned internal export failed");
    let header = std::fs::read_to_string(&output).expect("owned export output");
    if mode == "external" {
        assert!(!header.contains("TurboDBNote internal MySQL ordinary-table export"));
        println!("PASS: explicitly configured external client export");
    } else {
        assert!(header.contains("TurboDBNote internal MySQL ordinary-table export"));
        println!("PASS: internal export completed without CLI configuration");
    }
}
