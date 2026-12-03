use super::workbench::Rows;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NoteMeta {
    pub key: Vec<u8>,
    pub kind: String,
    pub ttl: i64,
    pub deadline: i64,
    pub fingerprint: Option<String>,
    pub cursor: Option<String>,
    pub editable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ValuePage {
    pub rows: Rows,
    pub kind: String,
    pub ttl: i64,
    pub cursor: Option<String>,
    pub offset: usize,
    pub text: Option<String>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mutation {
    pub key: Vec<u8>,
    pub kind: String,
    pub member: String,
    pub expected: Option<String>,
    pub value: String,
    pub delete: bool,
    #[serde(default)]
    pub delete_fingerprint: Option<String>,
}
impl Mutation {
    pub fn command(&self) -> &'static str {
        if self.delete {
            "delete"
        } else if self.expected.is_none() {
            "insert"
        } else {
            "update"
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.delete_fingerprint.as_ref().is_some_and(|v| {
            !self.delete || v.len() != 40 || !v.bytes().all(|b| b.is_ascii_hexdigit())
        }) {
            return Err("redis.write_invalid".into());
        }
        if self.key.is_empty()
            || self.key.len() > 4096
            || self.member.len() > 65536
            || self.value.len() > 65536
            || self.expected.as_ref().is_some_and(|v| v.len() > 65536)
            || !["none", "string", "hash", "set", "zset", "list"].contains(&self.kind.as_str())
            || (self.kind == "zset"
                && !self.delete
                && !self.value.parse::<f64>().is_ok_and(f64::is_finite))
            || (self.kind == "list"
                && self.expected.is_some()
                && self.member.parse::<u64>().is_err())
        {
            return Err("redis.write_invalid".into());
        }
        Ok(())
    }
}

// Exact, bounded snapshot for optimistic deletion. No DUMP of large or unsupported types.
const SNAPSHOT: &str = r#"
local function snapshot(key,kind)
 local command=({hash='HLEN',list='LLEN',set='SCARD',zset='ZCARD'})[kind]
 if kind~='string' and not command then return false end
 if command then local n=redis.pcall(command,key) if type(n)~='number' or n>1000 then return false end end
 local memory=redis.pcall('MEMORY','USAGE',key,'SAMPLES',0)
 if type(memory)~='number' or memory>65536 then return false end
 local dump=redis.pcall('DUMP',key)
 if type(dump)~='string' or #dump>65536 then return false end
 return redis.sha1hex(dump)
end
"#;
pub fn with_snapshot(body: &str) -> String {
    format!("{SNAPSHOT}\n{body}")
}

/// Atomic compare/write. String replacement preserves its remaining expiry, including Redis 5.
pub const WRITE_VALUE: &str = r#"
local key=KEYS[1]
local kind=redis.call('TYPE',key).ok
if kind~=ARGV[1] then return 0 end
if ARGV[2]=='delete' then
  if ARGV[7] and ARGV[7]~='' then
    if snapshot(key,kind)~=ARGV[7] then return 0 end
  end
  redis.call('DEL',key) return 1
end
local member=ARGV[3]
local expected=ARGV[4]
local has=ARGV[5]=='1'
local value=ARGV[6]
local old=false
if kind=='string' then
  if redis.call('STRLEN',key)>65536 then return 0 end
  old=redis.call('GET',key)
elseif kind=='hash' then old=redis.call('HGET',key,member)
elseif kind=='zset' then old=redis.call('ZSCORE',key,member)
elseif kind=='set' then old=redis.call('SISMEMBER',key,member)==1 and member or false
elseif kind=='list' and has then old=redis.call('LINDEX',key,member)
end
if has and old~=expected then return 0 end
if not has and old then return 0 end
local original_ttl=redis.call('PTTL',key)
if kind=='none' then redis.call('SET',key,value,'NX')
elseif kind=='string' then
  local ttl=redis.call('PTTL',key)
  redis.call('SET',key,value)
  if ttl>=0 then redis.call('PEXPIRE',key,ttl) end
elseif kind=='hash' then redis.call('HSET',key,member,value)
elseif kind=='zset' then redis.call('ZADD',key,value,member)
elseif kind=='set' then
  redis.call('SADD',key,value)
  if has and member~=value then redis.call('SREM',key,member) end
elseif kind=='list' then
  if has then redis.call('LSET',key,member,value) else redis.call('RPUSH',key,value) end
end
if original_ttl>=0 then redis.call('PEXPIRE',key,original_ttl) end
return 1
"#;
pub fn display(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s)
            if !s
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) =>
        {
            s.into()
        }
        _ => format!(
            "hex:{}",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ),
    }
}

// Read-only operations only. Bound the returned bytes inside Redis, before transfer to
// the client. COUNT is advisory; compact encodings can return more than requested.
pub const READ_PAGE: &str = r#"
local key=KEYS[1]
local kind=redis.call('TYPE',key).ok
local ttl=redis.call('TTL',key)
local size=tonumber(ARGV[2])
local offset=tonumber(ARGV[3])
local limit=65536
local rows={}
local used=0
local truncated=0
local next='0'
local function add(a,b)
  if used>=limit or #rows>=1000 then truncated=1 return end
  local left=limit-used
  if #a>left then a=string.sub(a,1,left) truncated=1 end
  used=used+#a
  if b then
    left=limit-used
    if #b>left then b=string.sub(b,1,left) truncated=1 end
    used=used+#b
    table.insert(rows,{a,b})
  else table.insert(rows,{a}) end
end
if kind=='string' then
  local length=redis.call('STRLEN',key)
  add(redis.call('GETRANGE',key,0,limit-1))
  if length>limit then truncated=1 end
elseif kind=='hash' or kind=='set' or kind=='zset' then
  local cmd=kind=='hash' and 'HSCAN' or (kind=='set' and 'SSCAN' or 'ZSCAN')
  local scan=redis.call(cmd,key,ARGV[1],'COUNT',size)
  next=scan[1]
  local step=kind=='set' and 1 or 2
  for i=1,#scan[2],step do add(scan[2][i],step==2 and scan[2][i+1] or nil) end
elseif kind=='list' then
  local values=redis.call('LRANGE',key,offset,offset+size-1)
  for i,value in ipairs(values) do add(tostring(offset+i-1),value) end
  if offset+#values<redis.call('LLEN',key) then next=tostring(offset+#values) end
elseif kind~='none' then
  return redis.error_reply('Unsupported key type')
end
return {kind,ttl,next,truncated,rows}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binary_and_text_are_distinguishable() {
        assert_eq!(display(b"hello"), "hello");
        assert_eq!(display(&[0, 255]), "hex:00ff");
        assert!(READ_PAGE.contains("GETRANGE"));
        assert!(!READ_PAGE.contains("redis.call('SET'"));
    }
}

/// Parse one bounded Redis read command; SQL quoting and command pipelines are not accepted.
pub fn read_command(text: &str) -> Result<Vec<String>, String> {
    if text.len() > 16384 {
        return Err("redis.note.invalid".into());
    }
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;
    for c in text.trim().chars() {
        if escaped {
            word.push(match c {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\\' => '\\',
                '"' => '"',
                '\'' => '\'',
                _ => return Err("redis.note.invalid".into()),
            });
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            started = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                word.push(c);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            started = true;
        } else if c.is_whitespace() {
            if started {
                args.push(std::mem::take(&mut word));
                started = false;
            }
        } else if c == '`' || c == ';' {
            return Err("redis.note.invalid".into());
        } else {
            word.push(c);
            started = true;
        }
    }
    if quote.is_some() || escaped {
        return Err("redis.note.invalid".into());
    }
    if started {
        args.push(word);
    }
    if args.is_empty() || args.len() > 65 {
        return Err("redis.note.invalid".into());
    }
    args[0] = args[0].to_ascii_uppercase();
    let valid = match args[0].as_str() {
        "GET" | "TYPE" | "TTL" | "PTTL" | "EXISTS" | "HLEN" | "LLEN" | "SCARD" | "ZCARD" => {
            args.len() == 2
        }
        "MGET" => args.len() >= 2,
        "HGET" | "ZSCORE" | "SISMEMBER" | "LINDEX" => args.len() == 3,
        "HSCAN" | "SSCAN" | "ZSCAN" => args.len() == 3 && args[2].parse::<u64>().is_ok(),
        "LRANGE" | "ZRANGE" => {
            args.len() == 4
                && args[2].parse::<u64>().is_ok()
                && args[3].parse::<u64>().is_ok_and(|end| {
                    args[2]
                        .parse::<u64>()
                        .is_ok_and(|start| end >= start && end - start < 200)
                })
        }
        _ => false,
    };
    if !valid {
        return Err("redis.note.invalid".into());
    }
    Ok(args)
}

#[cfg(test)]
mod note_tests {
    use super::*;
    #[test]
    fn bounded_reads_and_quoting() {
        assert_eq!(read_command("GET \"a b\"").unwrap(), vec!["GET", "a b"]);
        for sql in [
            "SET k v",
            "KEYS *",
            "GET `k`",
            "GET k; DEL k",
            "LRANGE k 0 -1",
            "LRANGE k 0 200",
            "EVAL x 0",
        ] {
            assert!(read_command(sql).is_err(), "{sql}");
        }
    }
}

#[cfg(test)]
mod mutation_permissions {
    use super::*;
    use crate::access_mode::AccessMode;
    #[test]
    fn note_modes_do_not_promote_mutations_or_override_global_limits() {
        let mut change = Mutation {
            key: b"key".to_vec(),
            kind: "string".into(),
            member: String::new(),
            expected: Some("old".into()),
            value: "new".into(),
            delete: false,
            delete_fingerprint: None,
        };
        for (expected, delete, command) in [
            (Some("old".into()), false, "update"),
            (None, false, "insert"),
            (None, true, "delete"),
        ] {
            change.expected = expected;
            change.delete = delete;
            assert_eq!(change.command(), command);
            assert!(!AccessMode::ReadOnly.allows_note(change.command()));
            assert_eq!(AccessMode::ReadWrite.allows_note(change.command()), !delete);
            assert!(AccessMode::Admin.allows_note(change.command()));
            assert!(!AccessMode::Admin.allows_note_effective(change.command(), false));
        }
    }
}
