//! Only for an explicitly caller-owned disposable localhost Redis fixture.
use turbodbn_services::{
    DatabaseKind,
    database::{
        Operation, OperationKind, OperationResult,
        workbench::{Action, Reply, Request},
    },
    mysql::{Event, Profile, Session, TlsMode},
};
fn read_page(
    request: &mut impl FnMut(Action) -> Result<OperationResult, String>,
    sql: &str,
) -> turbodbn_services::database::notebook_query::ResultPage {
    let OperationResult::Workbench(reply) =
        request(Action::NotePrepare { sql: sql.into() }).unwrap()
    else {
        panic!()
    };
    let Reply::NotePrepared(plan) = *reply else {
        panic!()
    };
    let OperationResult::Workbench(reply) = request(Action::NoteExecute {
        plan,
        confirmed: false,
        offset: 0,
        page_size: 20,
    })
    .unwrap() else {
        panic!()
    };
    let Reply::NoteResult(page) = *reply else {
        panic!()
    };
    page
}
fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .expect("owned port required");
    let (session, events) = Session::start(
        Profile {
            kind: DatabaseKind::Redis,
            driver_id: "redis".into(),
            host: "127.0.0.1".into(),
            port,
            database: "0".into(),
            tls: TlsMode::Disabled,
            ..Default::default()
        },
        String::new(),
        false,
    );
    loop {
        match events.recv_blocking().unwrap() {
            Event::Connected(_) => break,
            Event::Failed(_) => panic!("fixture connection failed"),
            _ => {}
        }
    }
    let mut id = 0;
    let mut request = |action| {
        id += 1;
        session
            .request(Operation {
                id,
                kind: OperationKind::Workbench(Box::new(Request {
                    database: "0".into(),
                    action,
                })),
            })
            .unwrap();
        loop {
            if let Event::Operation { id: n, result } = events.recv_blocking().unwrap()
                && n == id
            {
                return result;
            }
        }
    };
    if std::env::args().any(|a| a == "--metadata-denied") {
        let page = read_page(&mut request, "GET fixture");
        assert_eq!(page.rows.values[0][0].as_deref(), Some("hello"));
        let meta = page.grid.unwrap().redis.unwrap();
        assert_eq!(meta.deadline, -3);
        assert!(meta.fingerprint.is_none());
        println!(
            "PASS isolated Redis: reads survive unavailable snapshot/time commands; unsafe write fences remain unavailable."
        );
        return;
    }
    for text in [
        "GET fixture",
        "TTL fixture",
        "PTTL fixture",
        "TYPE fixture",
        "MGET fixture missing",
        "HSCAN hash 0",
        "LRANGE list 0 9",
    ] {
        let OperationResult::Workbench(reply) =
            request(Action::NotePrepare { sql: text.into() }).unwrap()
        else {
            panic!()
        };
        let Reply::NotePrepared(plan) = *reply else {
            panic!()
        };
        let OperationResult::Workbench(reply) = request(Action::NoteExecute {
            plan,
            confirmed: false,
            offset: 0,
            page_size: 20,
        })
        .unwrap() else {
            panic!()
        };
        let Reply::NoteResult(page) = *reply else {
            panic!()
        };
        assert!(page.read_only);
        assert!(!page.rows.values.is_empty());
    }
    assert!(
        request(Action::NotePrepare {
            sql: "SET fixture wrong".into()
        })
        .is_err()
    );
    assert!(
        request(Action::RedisExpiry {
            expected_deadline: None,
            expected_kind: None,
            key: b"fixture".to_vec(),
            seconds: Some(3600),
            confirmed: false
        })
        .is_err()
    );
    for seconds in [Some(172800), None] {
        assert!(
            request(Action::RedisExpiry {
                expected_deadline: None,
                expected_kind: None,
                key: b"fixture".to_vec(),
                seconds,
                confirmed: true
            })
            .is_ok()
        );
    }
    let empty = read_page(&mut request, "HSCAN absent 0");
    assert!(empty.rows.values.is_empty());
    assert_eq!(empty.grid.unwrap().redis.unwrap().ttl, -2);
    use turbodbn_services::database::redis_value::Mutation;
    let original = read_page(&mut request, "GET fixture")
        .grid
        .unwrap()
        .redis
        .unwrap();
    assert_eq!(original.ttl, -1);
    assert_eq!(original.deadline, -1);
    assert!(original.fingerprint.is_some());
    assert!(
        request(Action::RedisWrite(Mutation {
            key: b"fixture".to_vec(),
            kind: "string".into(),
            member: String::new(),
            expected: Some("hello".into()),
            value: "updated".into(),
            delete: false,
            delete_fingerprint: None
        }))
        .is_ok()
    );
    assert!(
        request(Action::RedisWrite(Mutation {
            key: b"fixture".to_vec(),
            kind: "string".into(),
            member: String::new(),
            expected: Some("hello".into()),
            value: "stale".into(),
            delete: false,
            delete_fingerprint: None
        }))
        .is_err()
    );
    assert!(
        request(Action::RedisWrite(Mutation {
            key: b"fixture".to_vec(),
            kind: "string".into(),
            member: String::new(),
            expected: None,
            value: String::new(),
            delete: true,
            delete_fingerprint: original.fingerprint
        }))
        .is_err()
    );
    assert!(
        request(Action::RedisExpiry {
            key: b"fixture".to_vec(),
            seconds: Some(3600),
            confirmed: true,
            expected_deadline: Some(-1),
            expected_kind: Some("string".into())
        })
        .is_ok()
    );
    assert!(
        request(Action::RedisExpiry {
            key: b"fixture".to_vec(),
            seconds: Some(60),
            confirmed: true,
            expected_deadline: Some(-1),
            expected_kind: Some("string".into())
        })
        .is_err()
    );
    let current = read_page(&mut request, "GET fixture")
        .grid
        .unwrap()
        .redis
        .unwrap();
    assert!(current.ttl > 3500);
    assert!(
        request(Action::RedisExpiry {
            key: b"fixture".to_vec(),
            seconds: None,
            confirmed: true,
            expected_deadline: Some(current.deadline),
            expected_kind: Some("string".into())
        })
        .is_ok()
    );
    let multi = read_page(&mut request, "MGET fixture hash missing");
    assert!(multi.grid.is_none());
    assert_eq!(multi.rows.columns, vec!["key", "type", "ttl", "value"]);
    assert_eq!(multi.rows.values.len(), 3);
    assert_eq!(multi.rows.values[1][1].as_deref(), Some("hash"));
    assert_eq!(multi.rows.values[1][3], None);
    let latest = read_page(&mut request, "GET fixture")
        .grid
        .unwrap()
        .redis
        .unwrap();
    assert!(
        request(Action::RedisWrite(Mutation {
            key: b"fixture".to_vec(),
            kind: "string".into(),
            member: String::new(),
            expected: None,
            value: String::new(),
            delete: true,
            delete_fingerprint: latest.fingerprint
        }))
        .is_ok()
    );
    let missing = read_page(&mut request, "GET fixture")
        .grid
        .unwrap()
        .redis
        .unwrap();
    assert_eq!(missing.ttl, -2);
    assert!(!missing.editable);
    println!(
        "PASS isolated Redis: Note TTL/type metadata, multi-Key TTL, collection reads, expiry and value conflict guards, bounded delete snapshots and persistence."
    );
}
