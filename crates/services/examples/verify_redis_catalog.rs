//! Verifies a caller-owned disposable localhost Redis fixture, including writes and deletion.
//! Requires DB 6 seeded with exactly prefix:needle:suffix and expiring; never use user servers.
use turbodbn_services::{
    DatabaseKind,
    database::{
        ObjectItem, Operation, OperationKind, OperationResult,
        workbench::{Action, Reply, Request},
    },
    mysql::{Event, Profile, Session},
};
fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("owned localhost port required");
    let p = Profile {
        kind: DatabaseKind::Redis,
        driver_id: "redis".into(),
        host: "127.0.0.1".into(),
        port,
        user: String::new(),
        tls: turbodbn_services::mysql::TlsMode::Disabled,
        database: "6".into(),
        ..Default::default()
    };
    let (session, events) = Session::start(p, String::new(), false);
    loop {
        match events.recv_blocking().unwrap() {
            Event::Connected(_) => break,
            Event::Failed(_) => panic!("owned Redis connection failed"),
            _ => {}
        }
    }
    session
        .request(Operation {
            id: 1,
            kind: OperationKind::Workbench(Box::new(Request {
                database: "6".into(),
                action: Action::RedisDatabaseStats,
            })),
        })
        .unwrap();
    loop {
        if let Event::Operation { id: 1, result } = events.recv_blocking().unwrap() {
            let OperationResult::Workbench(reply) = result.unwrap() else {
                panic!()
            };
            let Reply::RedisDatabaseStats(stats) = *reply else {
                panic!()
            };
            assert!(
                stats
                    .iter()
                    .any(|(db, keys, _, _)| db == "6" && *keys == Some(2))
            );
            assert!(
                stats
                    .iter()
                    .any(|(db, keys, _, _)| db == "0" && *keys == Some(0))
            );
            break;
        }
    }
    session
        .request(Operation {
            id: 2,
            kind: OperationKind::Details {
                database: "6".into(),
                object: ObjectItem::new(String::new(), "6".into(), "database".into()),
            },
        })
        .unwrap();
    loop {
        if let Event::Operation { id: 2, result } = events.recv_blocking().unwrap() {
            let OperationResult::Details(details) = result.unwrap() else {
                panic!()
            };
            assert!(
                details
                    .iter()
                    .any(|(k, v)| k == "Keys (DBSIZE)" && v == "2")
            );
            break;
        }
    }
    session
        .request(Operation {
            id: 3,
            kind: OperationKind::Workbench(Box::new(Request {
                database: "6".into(),
                action: Action::RedisScan {
                    cursor: None,
                    pattern: "needle".into(),
                },
            })),
        })
        .unwrap();
    loop {
        if let Event::Operation { id: 3, result } = events.recv_blocking().unwrap() {
            let OperationResult::Objects { items, .. } = result.unwrap() else {
                panic!()
            };
            assert!(items.iter().any(|item| item.name == "prefix:needle:suffix"));
            break;
        }
    }

    let mut sequence = 10;
    let mut request = |action| {
        sequence += 1;
        session
            .request(Operation {
                id: sequence,
                kind: OperationKind::Workbench(Box::new(Request {
                    database: "6".into(),
                    action,
                })),
            })
            .unwrap();
        loop {
            if let Event::Operation { id, result } = events.recv_blocking().unwrap()
                && id == sequence
            {
                break result;
            }
        }
    };
    for kind in ["string", "hash", "list", "set", "zset"] {
        let action = Action::RedisCreate {
            key: format!("owned:test:{kind}"),
            kind: kind.into(),
            member: if kind == "zset" {
                "1.5".into()
            } else {
                "field".into()
            },
            value: if kind == "zset" {
                "1.5".into()
            } else {
                "value".into()
            },
            ttl: Some(600),
            confirmed: true,
        };
        assert!(request(action.clone()).is_ok(), "create type {kind} failed");
        assert!(
            request(action).is_err(),
            "existing keys must not be overwritten"
        );
    }

    for (kind, original_member, original_value, edited_value) in [
        ("hash", "field", "value", "edited"),
        ("zset", "1.5", "1.5", "2.5"),
    ] {
        let key = format!("owned:test:{kind}").into_bytes();
        let mutation = turbodbn_services::database::redis_value::Mutation {
            key: key.clone(),
            kind: kind.into(),
            member: original_member.into(),
            expected: Some(original_value.into()),
            value: edited_value.into(),
            delete: false,
            delete_fingerprint: None,
        };
        assert!(
            request(Action::RedisWrite(mutation.clone())).is_ok(),
            "typed edit failed"
        );
        assert!(
            request(Action::RedisWrite(mutation)).is_err(),
            "stale edits must not overwrite"
        );
        assert!(
            request(Action::RedisWrite(
                turbodbn_services::database::redis_value::Mutation {
                    key: key.clone(),
                    kind: kind.into(),
                    member: "second".into(),
                    expected: None,
                    value: if kind == "zset" {
                        "3.5".into()
                    } else {
                        "added".into()
                    },
                    delete: false,
                    delete_fingerprint: None,
                }
            ))
            .is_ok()
        );
        let OperationResult::Workbench(reply) = request(Action::RedisValue {
            key,
            cursor: "0".into(),
            offset: 0,
            size: 20,
        })
        .unwrap() else {
            panic!()
        };
        let Reply::RedisValue(page) = *reply else {
            panic!()
        };
        assert_eq!(page.kind, kind, "editing must preserve type");
        assert!(page.ttl > 0 && page.ttl <= 600, "editing must preserve TTL");
        assert_eq!(page.rows.values.len(), 2);
        assert!(
            page.rows
                .values
                .iter()
                .any(
                    |row| row.first().and_then(|v| v.as_deref()) == Some(original_member)
                        && row.last().and_then(|v| v.as_deref()) == Some(edited_value)
                )
        );
    }
    let escaped = Action::RedisCreate {
        key: "owned[*]:test:key".into(),
        kind: "string".into(),
        member: String::new(),
        value: "value".into(),
        ttl: Some(600),
        confirmed: true,
    };
    assert!(request(escaped).is_ok());
    for (prefix, expected) in [("owned[*]:", 1), ("owned:", 5)] {
        let result = request(Action::RedisPrefixPrepare {
            prefix: prefix.as_bytes().to_vec(),
        })
        .unwrap();
        let OperationResult::Workbench(reply) = result else {
            panic!()
        };
        let Reply::RedisPrefixPlan { token, count } = *reply else {
            panic!()
        };
        assert_eq!(count, expected);
        assert!(
            request(Action::RedisPrefixDelete {
                token: token.clone(),
                confirmed: false
            })
            .is_err()
        );
        assert!(
            request(Action::RedisPrefixDelete {
                token: token.clone(),
                confirmed: true
            })
            .is_ok()
        );
        assert!(
            request(Action::RedisPrefixDelete {
                token,
                confirmed: true
            })
            .is_err(),
            "plan must be single-use"
        );
        let OperationResult::Workbench(reply) = request(Action::RedisPrefixPrepare {
            prefix: prefix.as_bytes().to_vec(),
        })
        .unwrap() else {
            panic!()
        };
        assert!(matches!(*reply, Reply::RedisPrefixPlan { count: 0, .. }));
    }
    assert!(
        request(Action::RedisPrefixPrepare {
            prefix: b"owned".to_vec()
        })
        .is_err()
    );
    println!(
        "PASS: catalog, counts, contains matching; five key types, hash/zset edits and additions, TTL preservation, stale-write rejection, no overwrite, escaped prefixes and confirmed single-use deletion"
    );
}
