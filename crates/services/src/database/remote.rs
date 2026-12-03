use super::*;
use serde_json::Value;
fn network(error: impl std::error::Error + 'static) -> String {
    if let Some(issue) = mysql::tls_cause(&error) {
        return issue.message().into();
    }
    "连接或请求失败，请检查地址、认证、TLS 配置及权限".into()
}
fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|_| "无法读取证书文件".into())
}
pub(super) struct HttpDatabase {
    client: reqwest::Client,
    url: reqwest::Url,
    user: String,
    password: String,
    script_session: String,
}
impl HttpDatabase {
    pub async fn open(p: &Profile, password: &str) -> Result<(Self, ServerInfo), String> {
        let begin = Instant::now();
        let mut url = reqwest::Url::parse(if p.tls == TlsMode::Disabled {
            "http://localhost"
        } else {
            "https://localhost"
        })
        .map_err(network)?;
        url.set_host(Some(&p.host))
            .map_err(|_| "ClickHouse 主机名无效")?;
        url.set_port(Some(p.port)).map_err(|_| "端口无效")?;
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(p.timeout_seconds.clamp(1, 60)))
            .timeout(p.execution_timeout())
            .danger_accept_invalid_certs(p.tls == TlsMode::Required);
        if !p.ca.is_empty() {
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(&read_file(&p.ca)?)
                    .map_err(|_| "CA 证书格式无效")?,
            );
        }
        if !p.client_cert.is_empty() {
            let mut pem = read_file(&p.client_cert)?;
            pem.extend_from_slice(b"\n");
            pem.extend(read_file(&p.client_key)?);
            builder = builder.identity(
                reqwest::Identity::from_pem(&pem).map_err(|_| "客户端证书/私钥格式无效")?,
            );
        }
        let this = Self {
            client: builder.build().map_err(network)?,
            url,
            user: p.user.clone(),
            password: password.into(),
            script_session: uuid::Uuid::new_v4().to_string(),
        };
        let rows = this
            .query(
                "SELECT version() AS version FORMAT JSONEachRow",
                &p.database,
                &[],
            )
            .await?;
        let version = rows
            .first()
            .and_then(|v| v["version"].as_str())
            .ok_or("ClickHouse 未返回版本")?
            .to_string();
        let databases = if p.database.is_empty() || p.list_all_databases {
            this.databases().await?
        } else {
            vec![p.database.clone()]
        };
        Ok((
            this,
            info(
                version,
                "UTF8",
                (!p.database.is_empty()).then(|| p.database.clone()),
                databases,
                if p.tls == TlsMode::Disabled {
                    ""
                } else {
                    "HTTPS / TLS"
                },
                begin.elapsed().as_millis(),
            ),
        ))
    }
    async fn query(
        &self,
        sql: &str,
        database: &str,
        params: &[(&str, &str)],
    ) -> Result<Vec<Value>, String> {
        let mut request = self
            .client
            .post(self.url.clone())
            .basic_auth(&self.user, Some(&self.password))
            .query(params)
            .body(sql.to_string());
        if !database.is_empty() {
            request = request.query(&[("database", database)]);
        }
        let mut response = request.send().await.map_err(network)?;
        if !response.status().is_success() {
            return Err(format!(
                "ClickHouse 请求失败（HTTP {}），请检查权限、配置与对象名称",
                response.status().as_u16()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            if bytes.len() + chunk.len() > 1024 * 1024 {
                return Err("ClickHouse 元数据响应超过 1 MiB".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(bytes).map_err(|_| "ClickHouse 响应不是 UTF-8")?;
        text.lines()
            .filter(|s| !s.trim().is_empty())
            .map(|s| serde_json::from_str(s).map_err(|_| "ClickHouse 元数据格式错误".into()))
            .collect()
    }
    async fn databases(&self) -> Result<Vec<String>, String> {
        Ok(self
            .query("SHOW DATABASES FORMAT JSONEachRow", "", &[])
            .await?
            .into_iter()
            .take(512)
            .filter_map(|v| {
                v["name"]
                    .as_str()
                    .or_else(|| v["Database"].as_str())
                    .map(String::from)
            })
            .collect())
    }
    pub async fn ping(&self) -> Result<(), String> {
        self.query("SELECT 1 FORMAT JSONEachRow", "", &[])
            .await
            .map(|_| ())
    }
    pub async fn operation(&self, p: &Profile, op: &Operation) -> Result<OperationResult, String> {
        match &op.kind {
            OperationKind::CopyDatabase { .. } => Err("当前数据库类型不支持直接复制数据库".into()),
            OperationKind::Workbench(r) => {
                let script = matches!(
                    r.action,
                    super::workbench::Action::ScriptPrepare { .. }
                        | super::workbench::Action::ScriptExecute { .. }
                );
                let mut access = HttpAccess {
                    client: self,
                    database: &r.database,
                    session: script.then_some(self.script_session.as_str()),
                };
                super::workbench::run(&mut access, p.kind, "", r)
                    .await
                    .map(|r| OperationResult::Workbench(Box::new(r)))
            }
            OperationKind::Databases => Ok(OperationResult::Databases(
                if p.database.is_empty() || p.list_all_databases {
                    self.databases().await?
                } else {
                    vec![p.database.clone()]
                },
            )),
            OperationKind::CreateDatabase {
                name,
                charset,
                collation,
            } => {
                if !charset.is_empty() || !collation.is_empty() {
                    return Err("ClickHouse 不支持库级字符集设置".into());
                }
                validate_name(p.kind, name)?;
                self.query(
                    "CREATE DATABASE {new_database:Identifier}",
                    "",
                    &[("param_new_database", name)],
                )
                .await?;
                Ok(OperationResult::Created(name.clone()))
            }
            OperationKind::Objects { database, .. } => {
                let rows=self.query("SELECT name,engine FROM system.tables WHERE database={db:String} ORDER BY name LIMIT 501 FORMAT JSONEachRow","",&[("param_db",database)]).await?;
                Ok(objects(
                    rows.into_iter()
                        .map(|v| {
                            ObjectItem::new(
                                String::new(),
                                v["name"].as_str().unwrap_or_default().into(),
                                v["engine"].as_str().unwrap_or("表").into(),
                            )
                        })
                        .collect(),
                ))
            }
            OperationKind::Details { database, object } => {
                let params = [
                    ("param_db", database.as_str()),
                    ("param_table", object.name.as_str()),
                ];
                let mut out = Vec::new();
                for row in self.query("SELECT name,type,default_expression FROM system.columns WHERE database={db:String} AND table={table:String} ORDER BY position LIMIT 500 FORMAT JSONEachRow","",&params).await? {
                    out.push((format!("列 · {}",row["name"].as_str().unwrap_or_default()),format!("{} · {}",row["type"].as_str().unwrap_or_default(),row["default_expression"].as_str().unwrap_or_default())));
                }
                match self.query("SELECT name,expr,type FROM system.data_skipping_indices WHERE database={db:String} AND table={table:String} LIMIT 500 FORMAT JSONEachRow","",&params).await {
                    Ok(rows)=>for row in rows {out.push((format!("索引 · {}",row["name"].as_str().unwrap_or_default()),format!("{} · {}",row["type"].as_str().unwrap_or_default(),row["expr"].as_str().unwrap_or_default())));},
                    Err(_)=>out.push(("索引".into(),"当前权限或服务端版本无法读取索引元数据".into())),
                }
                Ok(OperationResult::Details(out))
            }
        }
    }
}
pub(super) struct RedisDatabase {
    connection: redis::aio::MultiplexedConnection,
    cluster: bool,
    catalog_limited: bool,
    current: i64,
    prefix_plan: Option<(String, String, std::time::Instant, Vec<Vec<u8>>)>,
}
fn redis_contains_pattern(input: &str) -> String {
    if input.is_empty() {
        return "*".into();
    }
    if input
        .bytes()
        .any(|b| matches!(b, b'*' | b'?' | b'[' | b'\\'))
    {
        input.into()
    } else {
        format!("*{input}*")
    }
}
#[cfg(test)]
mod redis_pattern_tests {
    #[test]
    fn plain_text_matches_anywhere_and_explicit_globs_are_preserved() {
        for (input, expected) in [
            ("", "*"),
            ("user", "*user*"),
            ("订单:key", "*订单:key*"),
            ("user:*", "user:*"),
            ("a?b", "a?b"),
            ("[ab]*", "[ab]*"),
            ("a\\*b", "a\\*b"),
        ] {
            assert_eq!(super::redis_contains_pattern(input), expected);
        }
    }
}
impl RedisDatabase {
    pub async fn open(p: &Profile, password: &str) -> Result<(Self, ServerInfo), String> {
        let begin = Instant::now();
        let current = p.database.parse().unwrap_or(0);
        let info_conn = redis::ConnectionInfo {
            addr: if p.tls == TlsMode::Disabled {
                redis::ConnectionAddr::Tcp(p.host.clone(), p.port)
            } else {
                redis::ConnectionAddr::TcpTls {
                    host: p.host.clone(),
                    port: p.port,
                    insecure: p.tls == TlsMode::Required,
                    tls_params: None,
                }
            },
            redis: redis::RedisConnectionInfo {
                db: current,
                username: (!p.user.is_empty()).then(|| p.user.clone()),
                password: (!password.is_empty()).then(|| password.into()),
                ..Default::default()
            },
        };
        let client =
            if p.tls != TlsMode::Disabled && (!p.ca.is_empty() || !p.client_cert.is_empty()) {
                redis::Client::build_with_tls(
                    info_conn,
                    redis::TlsCertificates {
                        root_cert: if p.ca.is_empty() {
                            None
                        } else {
                            Some(read_file(&p.ca)?)
                        },
                        client_tls: if p.client_cert.is_empty() {
                            None
                        } else {
                            Some(redis::ClientTlsConfig {
                                client_cert: read_file(&p.client_cert)?,
                                client_key: read_file(&p.client_key)?,
                            })
                        },
                    },
                )
                .map_err(network)?
            } else {
                redis::Client::open(info_conn).map_err(network)?
            };
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(network)?;
        let _: String = redis::cmd("PING")
            .query_async(&mut connection)
            .await
            .map_err(network)?;
        let details: Option<String> = redis::cmd("INFO")
            .arg("server")
            .query_async(&mut connection)
            .await
            .ok();
        let cluster_info: Option<String> = redis::cmd("INFO")
            .arg("cluster")
            .query_async(&mut connection)
            .await
            .ok();
        let cluster = p.redis_cluster
            || cluster_info.is_some_and(|s| s.lines().any(|s| s.trim() == "cluster_enabled:1"));
        let version = details
            .and_then(|s| {
                s.lines().find_map(|l| {
                    l.strip_prefix("redis_version:")
                        .map(|s| s.trim().to_string())
                })
            })
            .unwrap_or("版本信息不可读".into());
        let mut this = Self {
            connection,
            cluster,
            catalog_limited: false,
            prefix_plan: None,
            current,
        };
        let databases = if !p.database.is_empty() && !p.list_all_databases {
            vec![p.database.clone()]
        } else {
            this.databases().await
        };
        let mut result = info(
            version,
            "二进制",
            Some(current.to_string()),
            databases,
            if p.tls == TlsMode::Disabled {
                ""
            } else {
                "TLS"
            },
            begin.elapsed().as_millis(),
        );
        if cluster {
            result.database_list_error =
                Some("Redis 集群仅显示 DB 0；Key 浏览范围为当前节点".into());
        }
        if !cluster && this.catalog_limited {
            result.database_list_error =
                Some("逻辑库枚举受权限或数量限制，可在连接配置中手动指定编号".into());
        }
        Ok((this, result))
    }
    async fn databases(&mut self) -> Vec<String> {
        if self.cluster {
            return vec!["0".into()];
        }
        let result: Result<Vec<String>, _> = redis::cmd("CONFIG")
            .arg("GET")
            .arg("databases")
            .query_async(&mut self.connection)
            .await;
        self.catalog_limited = result.is_err();
        let Some(count) = result
            .ok()
            .and_then(|r| r.get(1).and_then(|s| s.parse::<u32>().ok()))
        else {
            return vec![self.current.to_string()];
        };
        let count = count.min(512);
        (0..count).map(|n| n.to_string()).collect()
    }
    pub async fn ping(&mut self) -> Result<(), String> {
        redis::cmd("PING")
            .query_async::<String>(&mut self.connection)
            .await
            .map(|_| ())
            .map_err(network)
    }
    async fn select(&mut self, database: &str) -> Result<(), String> {
        let n = database
            .parse::<i64>()
            .map_err(|_| "Redis 数据库编号无效")?;
        if n < 0 || self.cluster && n != 0 {
            return Err("Redis 集群仅支持 DB 0".into());
        }
        if n != self.current {
            let _: String = redis::cmd("SELECT")
                .arg(n)
                .query_async(&mut self.connection)
                .await
                .map_err(network)?;
            self.current = n;
        }
        Ok(())
    }
    async fn scan(
        &mut self,
        database: &str,
        cursor: Option<&str>,
        pattern: &str,
    ) -> Result<OperationResult, String> {
        if pattern.len() > 512 {
            return Err("Key 筛选模式超过 512 字节".into());
        }
        let pattern = redis_contains_pattern(pattern);
        self.select(database).await?;
        let (next, keys): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
            .arg(cursor.unwrap_or("0"))
            .arg("MATCH")
            .arg(pattern)
            .arg("COUNT")
            .arg(100)
            .query_async(&mut self.connection)
            .await
            .map_err(network)?;
        let items = keys
            .into_iter()
            .take(500)
            .filter(|key| key.len() <= 4096)
            .map(|key| ObjectItem {
                schema: String::new(),
                name: String::from_utf8(key.clone())
                    .unwrap_or_else(|_| format!("二进制 Key · {} bytes", key.len())),
                kind: "Key".into(),
                key: Some(key),
            })
            .collect();
        Ok(OperationResult::Objects {
            items,
            cursor: (next != 0).then(|| next.to_string()),
            notice: self
                .cluster
                .then(|| "Redis 集群：仅当前节点；SCAN 为增量快照，变化中的 Key 可能重复".into()),
        })
    }
    async fn values(
        &mut self,
        database: &str,
        key: &[u8],
        cursor: &str,
        offset: usize,
        size: usize,
    ) -> Result<super::redis_value::ValuePage, String> {
        self.select(database).await?;
        if key.len() > 4096 || cursor.parse::<u64>().is_err() || !(1..=200).contains(&size) {
            return Err("Redis 读取参数超出上限".into());
        }
        let initial_kind: String = redis::cmd("TYPE")
            .arg(key)
            .query_async(&mut self.connection)
            .await
            .map_err(network)?;
        let (kind, ttl, next, truncated, data): (String, i64, String, i64, Vec<Vec<Vec<u8>>>) =
            if initial_kind == "string" {
                let ttl: i64 = redis::cmd("TTL")
                    .arg(key)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(network)?;
                let length: usize = redis::cmd("STRLEN")
                    .arg(key)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(network)?;
                let value: Vec<u8> = redis::cmd("GETRANGE")
                    .arg(key)
                    .arg(0)
                    .arg(65535)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(network)?;
                (
                    initial_kind,
                    ttl,
                    "0".into(),
                    i64::from(length > 65536),
                    vec![vec![value]],
                )
            } else if initial_kind == "none" {
                (initial_kind, -2, "0".into(), 0, vec![])
            } else {
                redis::cmd("EVAL")
                    .arg(super::redis_value::READ_PAGE)
                    .arg(1)
                    .arg(key)
                    .arg(cursor)
                    .arg(size)
                    .arg(offset)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(|_| {
                        "Redis 值读取失败：请检查 Key 类型及读取/EVAL 权限；只读脚本未修改数据"
                            .to_string()
                    })?
            };
        let mut rows = super::workbench::Rows {
            columns: match kind.as_str() {
                "hash" => vec!["field".into(), "value".into()],
                "zset" => vec!["member".into(), "score".into()],
                "list" => vec!["index".into(), "value".into()],
                _ => vec!["value".into()],
            },
            values: data
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|v| Some(super::redis_value::display(v)))
                        .collect()
                })
                .collect(),
        };
        let text = if kind == "string" {
            rows.values
                .first()
                .and_then(|r| r.first())
                .and_then(Clone::clone)
                .map(|s| {
                    serde_json::from_str::<serde_json::Value>(&s)
                        .ok()
                        .and_then(|v| serde_json::to_string_pretty(&v).ok())
                        .unwrap_or(s)
                })
        } else {
            None
        };
        if kind == "none" {
            rows.values.clear();
        }
        Ok(super::redis_value::ValuePage {
            rows,
            kind,
            ttl,
            cursor: (next != "0").then_some(next),
            offset,
            text,
            truncated: truncated != 0,
        })
    }
    pub async fn operation(
        &mut self,
        p: &Profile,
        op: &Operation,
    ) -> Result<OperationResult, String> {
        match &op.kind {
            OperationKind::CopyDatabase { .. } => Err("当前数据库类型不支持直接复制数据库".into()),
            OperationKind::Workbench(request) => match &request.action {
                super::workbench::Action::RedisExpiry {
                    key,
                    seconds,
                    confirmed,
                    expected_deadline,
                    expected_kind,
                } => {
                    if !confirmed
                        || !p.supports_mutation()
                        || key.is_empty()
                        || key.len() > 4096
                        || seconds.is_some_and(|n| n == 0 || n > 315360000)
                    {
                        return Err("redis.write_invalid".into());
                    }
                    self.select(&request.database).await?;
                    let result:i64=redis::cmd("EVAL").arg("if redis.replicate_commands then redis.replicate_commands() end if redis.call('EXISTS',KEYS[1])==0 then return 0 end if ARGV[2]~='' then local ttl=redis.call('PTTL',KEYS[1]) local deadline=tonumber(ARGV[2]) if deadline<0 then if ttl~=deadline then return 0 end else local now=redis.call('TIME') if ttl<0 or math.abs(tonumber(now[1])*1000+math.floor(tonumber(now[2])/1000)+ttl-deadline)>3 then return 0 end end end if ARGV[3]~='' and redis.call('TYPE',KEYS[1]).ok~=ARGV[3] then return 0 end if ARGV[1]=='persist' then redis.call('PERSIST',KEYS[1]) return 1 end return redis.call('EXPIRE',KEYS[1],ARGV[1])")
                        .arg(1).arg(key).arg(seconds.map(|v|v.to_string()).unwrap_or_else(||"persist".into())).arg(expected_deadline.map(|v|v.to_string()).unwrap_or_default()).arg(expected_kind.as_deref().unwrap_or_default()).query_async(&mut self.connection).await.map_err(|_|"redis.write_failed")?;
                    if result != 1 {
                        return Err("redis.write_conflict".into());
                    }
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::Executed,
                    )))
                }
                super::workbench::Action::NotePrepare { sql } => {
                    super::redis_value::read_command(sql)?;
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::NotePrepared(super::notebook_query::Plan {
                            sql: sql.clone(),
                            read_only: true,
                            confirm: false,
                            guards: vec![],
                        }),
                    )))
                }
                super::workbench::Action::NoteExecute {
                    plan,
                    offset,
                    page_size,
                    ..
                } => {
                    let args = super::redis_value::read_command(&plan.sql)?;
                    if !plan.read_only || plan.confirm || !plan.guards.is_empty() {
                        return Err("redis.note.invalid".into());
                    }
                    self.select(&request.database).await?;
                    let started = std::time::Instant::now();
                    let size = (*page_size).clamp(1, 200);
                    // Read bytes and cardinality in Lua before transferring a bounded response.
                    let script = r#"
local cmd=ARGV[1]
local a={}
for i=2,#ARGV-2 do a[#a+1]=ARGV[i] end
local offset=tonumber(ARGV[#ARGV-1])
local size=tonumber(ARGV[#ARGV])
local used=0
local function bounded(v)
 if v==false or v==nil then return false end
 if type(v)=='table' then if v.ok then return bounded(v.ok) end local out={} for i,x in ipairs(v) do if i>2000 then error('RESULT_LIMIT') end out[i]=bounded(x) end return out end
 if type(v)=='number' then return tostring(v) end
 if #v+used>65536 then error('RESULT_LIMIT') end
 used=used+#v return v
end
if cmd=='GET' then if redis.call('STRLEN',a[1])>65536 then error('RESULT_LIMIT') end
elseif cmd=='HGET' then if redis.call('HSTRLEN',a[1],a[2])>65536 then error('RESULT_LIMIT') end
elseif cmd=='MGET' then for _,k in ipairs(a) do local ty=redis.pcall('TYPE',k).ok if ty=='string' or not ty then if redis.call('STRLEN',k)>65536 then error('RESULT_LIMIT') end end end
elseif cmd=='HSCAN' or cmd=='SSCAN' or cmd=='ZSCAN' then a[#a+1]='COUNT' a[#a+1]=tostring(size)
elseif cmd=='LRANGE' or cmd=='ZRANGE' then
 local first=tonumber(a[2])+offset
 local last=math.min(tonumber(a[3]),first+size)
 a[2]=tostring(first) a[3]=tostring(last)
end
local kind,ttl,deadline='multi',-2,-2
if cmd~='MGET' then
kind=redis.pcall('TYPE',a[1]).ok or 'unknown'
ttl=redis.pcall('TTL',a[1]) if type(ttl)~='number' then ttl=-3 end
local pttl=redis.pcall('PTTL',a[1]) if type(pttl)~='number' then pttl=-3 end
deadline=pttl
if pttl>=0 then local now=redis.pcall('TIME') local current=redis.pcall('PTTL',a[1]) if now[1] and now[2] and type(current)=='number' and current>=0 then deadline=tonumber(now[1])*1000+math.floor(tonumber(now[2])/1000)+current else deadline=-3 end end
if ttl==-3 and pttl~=-3 then ttl=pttl<0 and pttl or math.floor(pttl/1000) end
end
local result=bounded(redis.call(cmd,unpack(a)))
if cmd=='MGET' then
 local rows={}
 for i,k in ipairs(a) do local ty=redis.pcall('TYPE',k) local ttl=redis.pcall('TTL',k) rows[i]={k,ty.ok or 'unknown',type(ttl)=='number' and tostring(ttl) or '-3',result[i]} end
 return {'multi',-2,-2,false,rows}
end
local fingerprint=snapshot(a[1],kind)
return {kind,ttl,deadline,fingerprint,result}
"#;
                    let mut command = redis::cmd("EVAL");
                    command.arg(super::redis_value::with_snapshot(script));
                    let keys = if args[0] == "MGET" {
                        &args[1..]
                    } else {
                        &args[1..2]
                    };
                    command.arg(keys.len());
                    for key in keys {
                        command.arg(key);
                    }
                    for a in &args {
                        command.arg(a);
                    }
                    command.arg(*offset).arg(size);
                    let envelope: redis::Value = command
                        .query_async(&mut self.connection)
                        .await
                        .map_err(|_| "redis.note.failed")?;
                    let redis::Value::Array(mut envelope) = envelope else {
                        return Err("redis.note.failed".into());
                    };
                    if envelope.len() != 5 {
                        return Err("redis.note.failed".into());
                    }
                    let value = envelope.pop().unwrap();
                    let fingerprint = match envelope.pop().unwrap() {
                        redis::Value::BulkString(b) => String::from_utf8(b).ok(),
                        _ => None,
                    };
                    let deadline = match envelope.pop().unwrap() {
                        redis::Value::Int(n) => n,
                        _ => -2,
                    };
                    let ttl = match envelope.pop().unwrap() {
                        redis::Value::Int(n) => n,
                        _ => -2,
                    };
                    let kind = match envelope.pop().unwrap() {
                        redis::Value::BulkString(b) => String::from_utf8(b).unwrap_or_default(),
                        _ => String::new(),
                    };
                    fn flatten(v: redis::Value, out: &mut Vec<Option<String>>) {
                        match v {
                            redis::Value::Nil => out.push(None),
                            redis::Value::BulkString(b) => {
                                out.push(Some(super::redis_value::display(&b)))
                            }
                            redis::Value::Array(values) => {
                                for v in values {
                                    flatten(v, out)
                                }
                            }
                            redis::Value::Int(n) => out.push(Some(n.to_string())),
                            redis::Value::SimpleString(s) => out.push(Some(s)),
                            _ => out.push(Some("(unsupported reply)".into())),
                        }
                    }
                    let mut values = vec![];
                    flatten(value, &mut values);
                    let scan = args[0].ends_with("SCAN");
                    let mut rows = super::workbench::Rows {
                        columns: vec!["value".into()],
                        values: vec![],
                    };
                    if scan {
                        let cursor = values.first().cloned().flatten();
                        if args[0] == "HSCAN" || args[0] == "ZSCAN" {
                            rows.columns = vec![
                                "cursor".into(),
                                if args[0] == "HSCAN" {
                                    "field"
                                } else {
                                    "member"
                                }
                                .into(),
                                if args[0] == "HSCAN" { "value" } else { "score" }.into(),
                            ];
                            for pair in values[1..].chunks(2) {
                                rows.values.push(vec![
                                    cursor.clone(),
                                    pair.first().cloned().flatten(),
                                    pair.get(1).cloned().flatten(),
                                ]);
                            }
                        } else {
                            rows.columns = vec!["cursor".into(), "member".into()];
                            for v in values.into_iter().skip(1) {
                                rows.values.push(vec![cursor.clone(), v]);
                            }
                        }
                        if rows.values.is_empty() {
                            let mut empty = vec![None; rows.columns.len()];
                            empty[0] = cursor;
                            rows.values.push(empty);
                        }
                    } else {
                        for v in values {
                            rows.values.push(vec![v]);
                        }
                    }
                    let next_cursor = if scan {
                        rows.values
                            .first()
                            .and_then(|r| r.first())
                            .and_then(Clone::clone)
                            .filter(|v| v != "0")
                    } else {
                        None
                    };
                    let more = next_cursor.is_some()
                        || (!scan
                            && ["LRANGE", "ZRANGE"].contains(&args[0].as_str())
                            && rows.values.len() > size);
                    if more && !scan {
                        rows.values.truncate(size);
                    }
                    let grid = if args[0] == "MGET" {
                        rows.columns =
                            vec!["key".into(), "type".into(), "ttl".into(), "value".into()];
                        rows.values = rows
                            .values
                            .into_iter()
                            .flat_map(|r| r.into_iter())
                            .collect::<Vec<_>>()
                            .chunks(4)
                            .map(|r| r.to_vec())
                            .collect();
                        None
                    } else {
                        let cursor = if scan {
                            rows.values
                                .first()
                                .and_then(|r| r.first())
                                .and_then(Clone::clone)
                                .filter(|v| v != "0")
                        } else if more {
                            Some("range".into())
                        } else {
                            None
                        };
                        if scan {
                            rows.columns.remove(0);
                            for row in &mut rows.values {
                                row.remove(0);
                            }
                            rows.values.retain(|row| row.iter().any(Option::is_some));
                        }
                        if args[0] == "HGET" || args[0] == "ZSCORE" || args[0] == "LINDEX" {
                            rows.columns = if args[0] == "HGET" {
                                vec!["field".into(), "value".into()]
                            } else if args[0] == "ZSCORE" {
                                vec!["member".into(), "score".into()]
                            } else {
                                vec!["index".into(), "value".into()]
                            };
                            for row in &mut rows.values {
                                row.insert(0, Some(args[2].clone()));
                            }
                        } else if args[0] == "LRANGE" {
                            rows.columns = vec!["index".into(), "value".into()];
                            let first = args[2].parse::<usize>().unwrap_or(0) + offset;
                            for (i, row) in rows.values.iter_mut().enumerate() {
                                row.insert(0, Some((first + i).to_string()));
                            }
                        }
                        let editable = [
                            "GET", "HGET", "HSCAN", "SSCAN", "ZSCAN", "LRANGE", "LINDEX", "ZSCORE",
                        ]
                        .contains(&args[0].as_str())
                            && kind != "none"
                            && kind != "unknown";
                        let key = args[1].as_bytes().to_vec();
                        let hex = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
                        Some(super::notebook_query::GridSource {
                            redis: Some(Box::new(super::redis_value::NoteMeta {
                                key,
                                kind: kind.clone(),
                                ttl,
                                deadline,
                                fingerprint,
                                cursor,
                                editable,
                            })),
                            object: Some(super::workbench::Object {
                                schema: hex.clone(),
                                name: args[1].clone(),
                                kind: "redis-key".into(),
                                parent: hex,
                                comment: String::new(),
                            }),
                            schema: super::workbench::Schema::default(),
                            editable,
                            complete_row: true,
                        })
                    };
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::NoteResult(super::notebook_query::ResultPage {
                            execution: None,
                            affected_rows: None,
                            grid,
                            rows,
                            more,
                            offset: *offset,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            read_only: true,
                        }),
                    )))
                }
                super::workbench::Action::RedisWrite(change) => {
                    change.validate()?;
                    self.select(&request.database).await?;
                    let applied: i64 = redis::cmd("EVAL")
                        .arg(super::redis_value::with_snapshot(
                            super::redis_value::WRITE_VALUE,
                        ))
                        .arg(1)
                        .arg(&change.key)
                        .arg(&change.kind)
                        .arg(if change.delete { "delete" } else { "write" })
                        .arg(&change.member)
                        .arg(change.expected.as_deref().unwrap_or_default())
                        .arg(if change.expected.is_some() { "1" } else { "0" })
                        .arg(&change.value)
                        .arg(change.delete_fingerprint.as_deref().unwrap_or_default())
                        .query_async(&mut self.connection)
                        .await
                        .map_err(|_| "redis.write_failed")?;
                    if applied != 1 {
                        return Err("redis.write_conflict".into());
                    }
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::Executed,
                    )))
                }
                super::workbench::Action::RedisValue {
                    key,
                    cursor,
                    offset,
                    size,
                } => self
                    .values(&request.database, key, cursor, *offset, *size)
                    .await
                    .map(|v| {
                        OperationResult::Workbench(Box::new(super::workbench::Reply::RedisValue(v)))
                    }),
                super::workbench::Action::RedisPrefixPrepare { prefix } => {
                    if prefix.is_empty() || prefix.len() > 4096 || !prefix.ends_with(b":") {
                        return Err("redis.directory.invalid".into());
                    }
                    self.select(&request.database).await?;
                    self.prefix_plan = None;
                    let mut pattern = Vec::new();
                    for byte in prefix {
                        if b"*?[]\\".contains(byte) {
                            pattern.push(b'\\');
                        }
                        pattern.push(*byte);
                    }
                    pattern.push(b'*');
                    let mut cursor = 0u64;
                    let mut keys = std::collections::BTreeSet::new();
                    let mut bytes = 0usize;
                    let start = std::time::Instant::now();
                    loop {
                        let (next, page): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
                            .arg(cursor)
                            .arg("MATCH")
                            .arg(&pattern)
                            .arg("COUNT")
                            .arg(200)
                            .query_async(&mut self.connection)
                            .await
                            .map_err(|_| "redis.directory.scan_failed")?;
                        for key in page {
                            if key.starts_with(prefix) && !keys.contains(&key) {
                                bytes += key.len();
                                keys.insert(key);
                            }
                        }
                        if keys.len() > 20000
                            || bytes > 512 * 1024
                            || start.elapsed().as_secs() > 60
                        {
                            return Err("redis.directory.limit".into());
                        }
                        cursor = next;
                        if cursor == 0 {
                            break;
                        }
                    }
                    let token = uuid::Uuid::new_v4().to_string();
                    let count = keys.len();
                    self.prefix_plan = Some((
                        token.clone(),
                        request.database.clone(),
                        std::time::Instant::now(),
                        keys.into_iter().collect(),
                    ));
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::RedisPrefixPlan { token, count },
                    )))
                }
                super::workbench::Action::RedisPrefixDelete { token, confirmed } => {
                    if !confirmed {
                        return Err("redis.directory.confirm".into());
                    }
                    let Some((saved, database, time, keys)) = self.prefix_plan.take() else {
                        return Err("redis.directory.expired".into());
                    };
                    if saved != *token
                        || database != request.database
                        || time.elapsed().as_secs() > 300
                    {
                        return Err("redis.directory.expired".into());
                    }
                    self.select(&database).await?;
                    for batch in keys.chunks(100) {
                        let mut pipeline = redis::pipe();
                        for key in batch {
                            pipeline.cmd("UNLINK").arg(key);
                        }
                        pipeline
                            .query_async::<Vec<u64>>(&mut self.connection)
                            .await
                            .map_err(|_| "redis.directory.partial")?;
                    }
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::Executed,
                    )))
                }
                super::workbench::Action::RedisCreate {
                    key,
                    kind,
                    member,
                    value,
                    ttl,
                    confirmed,
                } => {
                    if !confirmed
                        || key.is_empty()
                        || key.len() > 4096
                        || value.len() > 65536
                        || member.len() > 65536
                        || !matches!(kind.as_str(), "string" | "hash" | "list" | "set" | "zset")
                        || ttl.is_some_and(|v| v == 0 || v > 2147483647)
                        || kind == "zset" && !member.parse::<f64>().is_ok_and(f64::is_finite)
                    {
                        return Err("redis.write_invalid".into());
                    }
                    self.select(&request.database).await?;
                    let script = "if redis.call('EXISTS',KEYS[1])~=0 then return 0 end;local t=ARGV[1];if t=='string' then redis.call('SET',KEYS[1],ARGV[3]) elseif t=='hash' then redis.call('HSET',KEYS[1],ARGV[2],ARGV[3]) elseif t=='list' then redis.call('RPUSH',KEYS[1],ARGV[3]) elseif t=='set' then redis.call('SADD',KEYS[1],ARGV[3]) else redis.call('ZADD',KEYS[1],ARGV[2],ARGV[3]) end;if ARGV[4]~='' then redis.call('EXPIRE',KEYS[1],ARGV[4]) end;return 1";
                    let created: i64 = redis::cmd("EVAL")
                        .arg(script)
                        .arg(1)
                        .arg(key)
                        .arg(kind)
                        .arg(member)
                        .arg(value)
                        .arg(ttl.map(|v| v.to_string()).unwrap_or_default())
                        .query_async(&mut self.connection)
                        .await
                        .map_err(|_| "redis.write_failed")?;
                    if created != 1 {
                        return Err("redis.write_conflict".into());
                    }
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::Executed,
                    )))
                }
                super::workbench::Action::RedisDatabaseStats => {
                    let names = self.databases().await;
                    let info: Result<String, _> = redis::cmd("INFO")
                        .arg("keyspace")
                        .query_async(&mut self.connection)
                        .await;
                    let mut stats = std::collections::BTreeMap::new();
                    if let Ok(info) = &info {
                        for line in info.lines() {
                            if let Some((name, values)) = line.split_once(':')
                                && let Some(index) = name.strip_prefix("db")
                                && index.parse::<u32>().is_ok()
                            {
                                let value = |key: &str| {
                                    values.split(',').find_map(|part| {
                                        part.strip_prefix(key)?.trim().parse::<u64>().ok()
                                    })
                                };
                                stats.insert(
                                    index.to_string(),
                                    (value("keys="), value("expires="), value("avg_ttl=")),
                                );
                            }
                        }
                    }
                    let mut names = names;
                    names.extend(stats.keys().cloned());
                    names.push(self.current.to_string());
                    names.sort_by_key(|name| name.parse::<u32>().unwrap_or(u32::MAX));
                    names.dedup();
                    if self.cluster {
                        names = vec!["0".into()];
                    }
                    Ok(OperationResult::Workbench(Box::new(
                        super::workbench::Reply::RedisDatabaseStats(
                            names
                                .into_iter()
                                .map(|name| {
                                    let (keys, expires, ttl) =
                                        stats.get(&name).copied().unwrap_or(if info.is_ok() {
                                            (Some(0), Some(0), None)
                                        } else {
                                            (None, None, None)
                                        });
                                    (name, keys, expires, ttl)
                                })
                                .collect(),
                        ),
                    )))
                }
                super::workbench::Action::RedisScan { cursor, pattern } => {
                    self.scan(&request.database, cursor.as_deref(), pattern)
                        .await
                }
                _ => Err("Redis 使用 Key 浏览器，不支持关系表 SQL".into()),
            },
            OperationKind::Databases => Ok(OperationResult::Databases(
                if !p.database.is_empty() && !p.list_all_databases {
                    vec![p.database.clone()]
                } else {
                    self.databases().await
                },
            )),
            OperationKind::CreateDatabase { .. } => {
                Err("Redis 使用已有逻辑库，不支持 CREATE DATABASE".into())
            }
            OperationKind::Objects { database, cursor } => {
                self.scan(database, cursor.as_deref(), "*").await
            }
            OperationKind::Details { database, object } => {
                self.select(database).await?;
                if object.kind == "database" {
                    let count: u64 = redis::cmd("DBSIZE")
                        .query_async(&mut self.connection)
                        .await
                        .map_err(network)?;
                    return Ok(OperationResult::Details(vec![
                        ("Database".into(), database.clone()),
                        ("Keys (DBSIZE)".into(), count.to_string()),
                        (
                            "Scope".into(),
                            if self.cluster {
                                "Current cluster node"
                            } else {
                                "Selected logical database"
                            }
                            .into(),
                        ),
                    ]));
                }
                let key = object.key.as_deref().unwrap_or(object.name.as_bytes());
                let kind: String = redis::cmd("TYPE")
                    .arg(key)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(network)?;
                let ttl: i64 = redis::cmd("TTL")
                    .arg(key)
                    .query_async(&mut self.connection)
                    .await
                    .map_err(network)?;
                let mut out = vec![
                    ("类型".into(), kind.clone()),
                    (
                        "TTL".into(),
                        match ttl {
                            -1 => "永久".into(),
                            -2 => "已不存在".into(),
                            n => format!("{n} 秒"),
                        },
                    ),
                ];
                let command = match kind.as_str() {
                    "string" => Some("STRLEN"),
                    "hash" => Some("HLEN"),
                    "list" => Some("LLEN"),
                    "set" => Some("SCARD"),
                    "zset" => Some("ZCARD"),
                    "stream" => Some("XLEN"),
                    _ => None,
                };
                if let Some(command) = command {
                    let size: i64 = redis::cmd(command)
                        .arg(key)
                        .query_async(&mut self.connection)
                        .await
                        .map_err(network)?;
                    out.push(("长度 / 元素数".into(), size.to_string()));
                }
                Ok(OperationResult::Details(out))
            }
        }
    }
}

struct HttpAccess<'a> {
    client: &'a HttpDatabase,
    database: &'a str,
    session: Option<&'a str>,
}
impl super::workbench::Access for HttpAccess<'_> {
    fn query<'a>(&'a mut self, sql: &'a str) -> super::workbench::Query<'a> {
        Box::pin(async move {
            let database = if sql
                .starts_with("SELECT name, engine FROM system.databases WHERE name=")
                || super::clickhouse_sql::classify(sql, self.database)
                    .is_ok_and(|c| c.object_kind == "database")
            {
                ""
            } else {
                self.database
            };
            let mut params = vec![
                ("default_format", "JSONCompact"),
                ("wait_end_of_query", "1"),
            ];
            if !database.is_empty() {
                params.push(("database", database));
            }
            if let Some(session) = self.session {
                params.push(("session_id", session));
            }
            let mut response = self
                .client
                .client
                .post(self.client.url.clone())
                .basic_auth(&self.client.user, Some(&self.client.password))
                .query(&params)
                .body(sql.to_owned())
                .send()
                .await
                .map_err(network)?;
            if !response.status().is_success()
                || response
                    .headers()
                    .contains_key("X-ClickHouse-Exception-Code")
            {
                return Err(super::clickhouse_sql::http_error(
                    response.status().as_u16(),
                    response
                        .headers()
                        .get("X-ClickHouse-Exception-Code")
                        .and_then(|h| h.to_str().ok()),
                ));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if bytes.len() + chunk.len() > super::workbench::MAX_BYTES {
                    return Err("notes.metadata.limit".into());
                }
                bytes.extend_from_slice(&chunk);
            }
            if bytes.iter().all(u8::is_ascii_whitespace) {
                return Ok(super::workbench::Rows::default());
            }
            let json: Value =
                serde_json::from_slice(&bytes).map_err(|_| "clickhouse.http.response")?;
            let meta = json["meta"].as_array().ok_or("clickhouse.http.response")?;
            if meta.len() > 512 {
                return Err("notes.metadata.limit".into());
            }
            let columns = meta
                .iter()
                .map(|m| {
                    m["name"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("clickhouse.http.response")
                })
                .collect::<Result<Vec<_>, _>>()?;
            let values = json["data"]
                .as_array()
                .ok_or("clickhouse.http.response")?
                .iter()
                .map(|r| {
                    meta.iter()
                        .enumerate()
                        .map(|(index, m)| {
                            let v = if r.is_array() {
                                &r[index]
                            } else {
                                &r[m["name"].as_str().unwrap_or_default()]
                            };
                            if v.is_null() {
                                None
                            } else {
                                Some(
                                    v.as_str()
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| v.to_string()),
                                )
                            }
                        })
                        .collect()
                })
                .collect();
            Ok(super::workbench::Rows { columns, values })
        })
    }
}

#[cfg(test)]
mod clickhouse_tests {
    use super::*;
    use crate::database::{clickhouse_fixture::Fixture, notebook_query as note, workbench::Access};
    #[tokio::test]
    async fn clickhouse_note_queries_have_metadata_no_transactions_and_guard_mutations() {
        let fixture = Fixture::new();
        let (client, _) = HttpDatabase::open(&fixture.profile, "").await.unwrap();
        let mut c = HttpAccess {
            client: &client,
            database: "fixture",
            session: Some("owned-fixture-session"),
        };
        let plan = note::prepare(
            &mut c,
            DatabaseKind::ClickHouse,
            "fixture",
            "24.8",
            "SELECT id,label FROM items",
        )
        .await
        .unwrap();
        let result = note::execute(
            &mut c,
            DatabaseKind::ClickHouse,
            "fixture",
            "24.8",
            &plan,
            false,
            (0, 20),
        )
        .await
        .unwrap();
        assert_eq!(result.rows.columns, vec!["id", "label"]);
        assert_eq!(result.rows.values.len(), 20);
        assert!(result.more);
        let sql = "ALTER TABLE fixture.items UPDATE label='x' WHERE id=1";
        let plan = note::prepare_script(&mut c, DatabaseKind::ClickHouse, "fixture", "24.8", sql)
            .await
            .unwrap();
        assert_eq!(plan.guards.len(), 1);
        assert!(
            note::execute_script(
                &mut c,
                DatabaseKind::ClickHouse,
                "fixture",
                "24.8",
                &plan,
                false
            )
            .await
            .is_err()
        );
        let result = note::execute_script(
            &mut c,
            DatabaseKind::ClickHouse,
            "fixture",
            "24.8",
            &plan,
            true,
        )
        .await
        .unwrap();
        assert_eq!(result.execution.unwrap().status, "submitted");
        assert_eq!(result.affected_rows, None);
        let mut changed = plan.clone();
        changed.guards[0].stamp = Some("stale".into());
        assert!(
            note::execute_script(
                &mut c,
                DatabaseKind::ClickHouse,
                "fixture",
                "24.8",
                &changed,
                true
            )
            .await
            .is_err()
        );
        let seen = fixture.seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|r| r.sql == sql).count(), 1);
        assert!(
            !seen
                .iter()
                .any(|r| r.sql.contains("TRANSACTION") || r.sql == "ROLLBACK")
        );
        assert!(seen.iter().skip(1).all(|r| {
            r.params
                .get("session_id")
                .is_some_and(|s| s == "owned-fixture-session")
        }));
    }
    #[tokio::test]
    async fn clickhouse_http_errors_are_sanitized_including_late_errors() {
        let fixture = Fixture::new();
        let (client, _) = HttpDatabase::open(&fixture.profile, "").await.unwrap();
        let mut c = HttpAccess {
            client: &client,
            database: "fixture",
            session: None,
        };
        assert_eq!(
            c.query("SELECT fixture_denied").await.unwrap_err(),
            "clickhouse.http.permission"
        );
        assert_eq!(
            c.query("SELECT fixture_late_error").await.unwrap_err(),
            "clickhouse.http.syntax"
        );
    }
}
