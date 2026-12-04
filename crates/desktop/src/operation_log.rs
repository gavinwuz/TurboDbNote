//! Only structured operation facts enter persistent logs; never SQL, credentials or raw errors.
use std::{
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum Kind {
    Http,
    Note,
    Connection,
    Query,
    Metadata,
    Create,
    Export,
    Import,
    Copy,
    Update,
    Driver,
}
impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Http => "output.operation.http",
            Self::Note => "output.operation.note",
            Self::Connection => "output.operation.connection",
            Self::Query => "output.operation.query",
            Self::Metadata => "output.operation.metadata",
            Self::Create => "output.operation.create",
            Self::Export => "output.operation.export",
            Self::Import => "output.operation.import",
            Self::Copy => "output.operation.copy",
            Self::Update => "output.operation.update",
            Self::Driver => "output.operation.driver",
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Note => "note",
            Self::Connection => "connection",
            Self::Query => "query",
            Self::Metadata => "metadata",
            Self::Create => "create",
            Self::Export => "export",
            Self::Import => "import",
            Self::Copy => "copy",
            Self::Update => "update",
            Self::Driver => "driver",
        }
    }
}
#[derive(Clone, Copy)]
pub enum Phase {
    Started,
    Preview,
    Prepared,
    Progress,
    Succeeded,
    Failed,
    Cancelled,
    Disconnected,
}
impl Phase {
    pub fn key(self) -> &'static str {
        match self {
            Self::Started => "output.operation.started",
            Self::Preview => "output.operation.preview",
            Self::Prepared => "output.operation.prepared",
            Self::Progress => "output.operation.progress",
            Self::Succeeded => "output.operation.succeeded",
            Self::Failed => "output.operation.failed",
            Self::Cancelled => "output.operation.cancelled",
            Self::Disconnected => "output.operation.disconnected",
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Preview => "preview",
            Self::Prepared => "prepared",
            Self::Progress => "progress",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Disconnected => "disconnected",
        }
    }
}
#[derive(Clone)]
pub struct Record {
    pub task: Uuid,
    pub context: String,
    pub source: Option<Uuid>,
    pub target: Option<Uuid>,
    pub kind: Kind,
    pub phase: Phase,
    pub elapsed_ms: u64,
    pub queued_ms: Option<u64>,
    pub execution_ms: Option<u64>,
    pub rows: u64,
    pub affected_rows: Option<u64>,
    pub command: bool,
    pub bytes: u64,
    pub failure: &'static str,
}
impl Record {
    pub fn new(task: Uuid, kind: Kind, phase: Phase) -> Self {
        Self {
            task,
            context: String::new(),
            source: None,
            target: None,
            kind,
            phase,
            elapsed_ms: 0,
            queued_ms: None,
            execution_ms: None,
            rows: 0,
            affected_rows: None,
            command: false,
            bytes: 0,
            failure: "-",
        }
    }
    pub fn line(&self) -> String {
        format!(
            "{} task={} source={} target={} {} {} elapsed_ms={} rows={} bytes={} class={} affected_rows={} command={} queued_ms={} execution_ms={}\n",
            chrono::Utc::now().to_rfc3339(),
            self.task,
            self.source
                .map(|id| id.to_string())
                .unwrap_or_else(|| "-".into()),
            self.target
                .map(|id| id.to_string())
                .unwrap_or_else(|| "-".into()),
            self.kind.code(),
            self.phase.code(),
            self.elapsed_ms,
            self.rows,
            self.bytes,
            self.failure,
            self.affected_rows
                .map(|n| n.to_string())
                .unwrap_or_else(|| "unavailable".into()),
            self.command,
            self.queued_ms
                .map_or_else(|| "unavailable".into(), |n| n.to_string()),
            self.execution_ms
                .map_or_else(|| "unavailable".into(), |n| n.to_string())
        )
    }
}
pub fn failure_class(error: &str) -> &'static str {
    let s = error.to_lowercase();
    if s.starts_with("sql 执行失败，请检查语法、权限及对象") {
        "operation"
    } else if s.contains("1064") {
        "syntax"
    } else if s.contains("1146") {
        "schema"
    } else if s.contains("取消") {
        "cancelled"
    } else if s.contains("1045") || s.contains("凭据") || s.contains("认证") {
        "authentication"
    } else if s.contains("tls") || s.contains("证书") {
        "tls"
    } else if s.contains("权限")
        || matches!(
            error,
            "notes.access.blocked"
                | "settings.sql_policy_blocked"
                | "mysql.error.command_denied"
                | "mysql.error.privilege_1227"
                | "mysql.error.trigger_privilege_1419"
        )
    {
        "permission"
    } else if s.contains("网络") {
        "network"
    } else if s.contains("参数不兼容") || s.contains("未找到") || s.contains("驱动") {
        "driver"
    } else if s.contains("已存在") {
        "exists"
    } else if s.contains("超时") || matches!(error, "browser.timeout" | "script.error.timeout") {
        "timeout"
    } else if s.contains("约束") || s.contains("主键") || s.contains("结构") {
        "schema"
    } else if s.contains("文件") || s.contains("磁盘") {
        "file"
    } else {
        "operation"
    }
}
pub struct Journal {
    pub directory: PathBuf,
    sender: mpsc::SyncSender<String>,
    pub failed: Arc<AtomicBool>,
    dropped: Arc<AtomicUsize>,
}
impl Journal {
    pub fn new(directory: PathBuf) -> Self {
        let log_directory = directory.clone();
        let (sender, receiver) = mpsc::sync_channel::<String>(256);
        let failed = Arc::new(AtomicBool::new(false));
        let state = failed.clone();
        let dropped = Arc::new(AtomicUsize::new(0));
        let lost = dropped.clone();
        std::thread::spawn(move || {
            let id = Uuid::new_v4();
            let mut part = 0;
            let mut bytes = 0;
            let mut file = None;
            for line in receiver {
                let result = (|| -> std::io::Result<()> {
                    if file.is_none() || bytes >= 10 * 1024 * 1024 {
                        std::fs::create_dir_all(&directory)?;
                        part += 1;
                        file = Some(
                            std::fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(directory.join(format!("operations-{id}-{part}.log")))?,
                        );
                        bytes = 0;
                    }
                    let file = file.as_mut().unwrap();
                    let skipped = lost.swap(0, Ordering::Relaxed);
                    if skipped > 0 {
                        writeln!(file, "dropped_events={skipped}")?;
                    }
                    file.write_all(line.as_bytes())?;
                    file.flush()?;
                    bytes += line.len();
                    Ok(())
                })();
                if result.is_err() {
                    state.store(true, Ordering::Relaxed);
                    file = None;
                }
            }
        });
        Self {
            directory: log_directory,
            sender,
            failed,
            dropped,
        }
    }
    pub fn write(&self, record: &Record) {
        if self.sender.try_send(record.line()).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn failure_key(class: &str) -> &'static str {
    match class {
        "syntax" => "output.failure.syntax",
        "schema" => "output.failure.schema",
        "cancelled" => "output.failure.cancelled",
        "authentication" => "output.failure.authentication",
        "tls" => "output.failure.tls",
        "permission" => "output.failure.permission",
        "network" => "output.failure.network",
        "driver" => "output.failure.driver",
        "exists" => "output.failure.exists",
        "timeout" => "output.failure.timeout",
        "file" => "output.failure.file",
        _ => "output.failure.operation",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_events_reach_disk() {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::new(root.path().to_path_buf());
        let id = Uuid::new_v4();
        journal.write(&Record::new(id, Kind::Export, Phase::Started));
        journal.write(&Record::new(id, Kind::Export, Phase::Succeeded));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let text = std::fs::read_dir(root.path())
                .unwrap()
                .flatten()
                .filter_map(|f| std::fs::read_to_string(f.path()).ok())
                .collect::<String>();
            if text.contains("export succeeded") {
                assert!(text.lines().count() == 2 && text.contains(&id.to_string()));
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "journal did not flush"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn raw_error_details_never_enter_journal() {
        assert_eq!(
            failure_class(
                "SQL 执行失败，请检查语法、权限及对象是否存在；写入可能已生效，请勿盲目重试"
            ),
            "operation"
        );
        assert_eq!(failure_class("mysql.error.syntax_1064"), "syntax");
        assert_eq!(failure_class("mysql.error.table_missing_1146"), "schema");
        let mut record = Record::new(Uuid::new_v4(), Kind::Connection, Phase::Failed);
        record.failure = failure_class("ERROR 1045 authentication: hidden-detail");
        let text = record.line();
        assert!(
            text.contains("class=authentication")
                && !text.contains("hidden-detail")
                && !text.contains("1045")
        );
    }
}
