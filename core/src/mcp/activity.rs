//! Bounded desktop-only previews. The persistent audit remains metadata-only.
use super::McpBridge;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const MAX_ROWS: usize = 64;
const CAP: usize = 4096;

fn sensitive(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [
        "password",
        "passphrase",
        "passwd",
        "authorization",
        "bearer ",
        "private key",
        "private_key",
        "token",
        "secret",
        "cookie",
        "apikey",
        "api_key",
        "api-key",
        "access_key",
        "ssh-rsa ",
        "ssh-ed25519 ",
        ".env",
        ".ssh/",
        "id_rsa",
        "id_ed25519",
        ".pem",
        ".p12",
        "credentials",
        "sk-",
        "ghp_",
        "-----begin",
        "密码",
        "口令",
        " -p ",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
        || (lower.contains("://") && lower.contains('@'))
}

fn clip(v: &str, n: usize) -> String {
    if v.len() <= n {
        return v.to_owned();
    }
    let mut end = n;
    while !v.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…（已截断）", &v[..end])
}

pub fn preview_text(s: &str) -> String {
    let s = clip(s, CAP);
    if sensitive(&s) {
        return "［含敏感信息，已隐藏］".into();
    }
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

// Drop unknown fields rather than blacklisting new credential parameters.
// Only a bounded number of scalar values are ever copied from a large tool reply.
fn safe_value(v: &Value, token: &str, depth: u8, budget: &mut usize) -> Value {
    if depth > 5 || *budget == 0 {
        return json!("…");
    }
    *budget -= 1;
    match v {
        Value::Object(map) => {
            let mut result = serde_json::Map::new();
            for (k, x) in map {
                if x.is_null() || *budget == 0 {
                    continue;
                }
                if matches!(
                    k.as_str(),
                    "password"
                        | "passphrase"
                        | "private_key_path"
                        | "content_base64"
                        | "token"
                        | "authorization"
                ) {
                    result.insert(k.clone(), json!("［已隐藏］"));
                    continue;
                }
                if !matches!(
                    k.as_str(),
                    "command"
                        | "connection"
                        | "connection_id"
                        | "session_id"
                        | "path"
                        | "content"
                        | "bytes_written"
                        | "encoding"
                        | "size"
                        | "success"
                        | "stdout"
                        | "stderr"
                        | "signal"
                        | "exit_code"
                        | "completed"
                        | "truncated"
                        | "interruption"
                        | "error"
                        | "entries"
                        | "name"
                        | "is_dir"
                        | "dir"
                        | "mode"
                        | "modified"
                        | "permissions"
                        | "stats"
                        | "cpu_percent"
                        | "cpu_cores"
                        | "load1"
                        | "mem_percent"
                        | "mem_total_kb"
                        | "mem_used_kb"
                        | "swap_percent"
                        | "swap_used_kb"
                        | "swap_total_kb"
                        | "disk_percent"
                        | "disk_total_kb"
                        | "disk_used_kb"
                        | "disks"
                        | "total_kb"
                        | "used_kb"
                        | "percent"
                        | "mount"
                        | "net_rx_per_sec"
                        | "net_tx_per_sec"
                        | "uptime_secs"
                        | "os"
                        | "connections"
                        | "open_sessions"
                        | "tabs"
                        | "closed_tabs"
                        | "reused"
                        | "closed"
                        | "protocol"
                        | "folder"
                        | "status"
                        | "auth_method"
                        | "port"
                        | "id"
                        | "count"
                ) {
                    continue;
                }
                result.insert(k.clone(), safe_value(x, token, depth + 1, budget));
            }
            Value::Object(result)
        }
        Value::Array(items) => {
            let mut result: Vec<_> = items
                .iter()
                .take(24)
                .map(|item| safe_value(item, token, depth + 1, budget))
                .collect();
            if items.len() > 24 {
                result.push(json!(format!("…共 {} 项", items.len())))
            }
            Value::Array(result)
        }
        Value::String(s) => json!(if s.contains(token) {
            "［已隐藏］".to_string()
        } else {
            preview_text(s)
        }),
        _ => v.clone(),
    }
}

fn preview(v: &Value, token: &str) -> String {
    let safe = safe_value(v, token, 0, &mut 144);
    clip(
        &serde_json::to_string_pretty(&safe).unwrap_or_default(),
        CAP,
    )
}
fn field(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

#[derive(Default, Clone)]
pub struct Activity(Arc<Mutex<Feed>>);
#[derive(Default)]
struct Feed {
    revision: u64,
    rows: VecDeque<Entry>,
}
struct Entry {
    id: u64,
    time: u64,
    client: String,
    tool: String,
    target: String,
    state: &'static str,
    ms: u64,
    request: String,
    response: String,
}
pub(super) struct Call {
    feed: Activity,
    id: u64,
    started: Instant,
    private: bool,
}
impl Activity {
    pub fn revision(&self) -> u64 {
        self.0.lock().unwrap().revision
    }
    pub fn clear(&self) {
        let mut feed = self.0.lock().unwrap();
        feed.rows.clear();
        feed.revision += 1;
    }
    pub fn summaries(&self) -> Value {
        let feed = self.0.lock().unwrap();
        let rows:Vec<_>=feed.rows.iter().map(|e|json!({"id":e.id,"time":e.time,"client":e.client,"tool":e.tool,"target":e.target,"status":e.state,"ms":e.ms})).collect();
        json!({"revision":feed.revision,"rows":rows})
    }
    pub fn detail(&self, id: u64) -> Option<Value> {
        let feed = self.0.lock().unwrap();
        feed.rows
            .iter()
            .find(|e| e.id == id)
            .map(|e| json!({"id":e.id,"request":e.request,"response":e.response,"status":e.state}))
    }
}
impl McpBridge {
    pub(super) fn record(&self, tool: &str, target: &str, args: &Value) -> Option<Call> {
        let log = self.activity.as_ref()?;
        let token = self.desktop_token()?;
        let private = ["command", "path"]
            .iter()
            .any(|key| sensitive(field(&args[*key])) || field(&args[*key]).contains(token));
        let request = if private {
            "［敏感操作，已隐藏］".into()
        } else {
            preview(args, token)
        };
        let mut feed = log.0.lock().unwrap();
        feed.revision += 1;
        let id = feed.revision;
        if feed.rows.len() >= MAX_ROWS {
            feed.rows.pop_back();
        }
        feed.rows.push_front(Entry {
            id,
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            client: self.grant().client.clone(),
            tool: tool.to_owned(),
            target: if target.contains(token) {
                "［已隐藏］".into()
            } else {
                clip(&preview_text(target), 128)
            },
            state: "running",
            ms: 0,
            request,
            response: String::new(),
        });
        Some(Call {
            feed: log.clone(),
            id,
            started: Instant::now(),
            private,
        })
    }
}

impl Call {
    fn save(&self, state: &'static str, response: String) {
        let mut feed = self.feed.0.lock().unwrap();
        if let Some(e) = feed
            .rows
            .iter_mut()
            .find(|e| e.id == self.id && e.state == "running")
        {
            e.state = state;
            e.ms = self.started.elapsed().as_millis() as u64;
            e.response = response;
            feed.revision += 1;
        }
    }
    pub(super) fn finish(self, outcome: &Result<Value>, token: Option<&str>) {
        let state = match outcome {
            Ok(v) if v["success"] != false => "ok",
            Err(e) if e.to_string().contains("approval declined") => "denied",
            _ => "failed",
        };
        let response = match token {
            Some(t) if !self.private => match outcome {
                Ok(v) => preview(v, t),
                Err(e) => preview(&json!({"error":e.to_string()}), t),
            },
            _ => "［已隐藏］".into(),
        };
        self.save(state, response)
    }
}
impl Drop for Call {
    fn drop(&mut self) {
        self.save("cancelled", String::new());
    }
}

pub fn audit_history() -> Result<Value> {
    let p = crate::storage::workspace_path()?.with_file_name("mcp-audit.sqlite3");
    if !p.try_exists()? {
        return Ok(json!([]));
    }
    ensure!(p.is_file() && !p.is_symlink(), "invalid audit path");
    let db = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", "OFF")?;
    history(&db)
}
fn history(db: &Connection) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT rowid,time,client,tool,target,status FROM events ORDER BY rowid DESC LIMIT 100",
    )?;
    let rows=stmt.query_map([],|r|{
        Ok(json!({"id":r.get::<_,i64>(0)?,"time":r.get::<_,i64>(1)?,"client":r.get::<_,String>(2)?,"tool":r.get::<_,String>(3)?,"target":r.get::<_,String>(4)?,"status":r.get::<_,String>(5)?}))
    })?;
    let valid = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let tools = super::RShellMcpServer::tool_catalog();
    let mut result = Vec::new();
    for row in rows {
        let row = row?;
        if valid(field(&row["client"]))
            && valid(field(&row["target"]))
            && tools.iter().any(|(n, _)| n == field(&row["tool"]))
            && matches!(
                field(&row["status"]),
                "ok" | "failed-or-denied" | "requested" | "approved"
            )
        {
            result.push(row)
        }
    }
    Ok(Value::Array(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (std::sync::Arc<McpBridge>, Activity) {
        let activity = Activity::default();
        let bridge =
            McpBridge::for_desktop(Default::default(), Default::default(), activity.clone())
                .unwrap();
        (bridge, activity)
    }
    #[test]
    fn ongoing_and_finished_previews_are_separate_and_bounded() {
        let (b, log) = fixture();
        let row = b
            .record(
                "ssh_exec",
                "fixture",
                &json!({"command":"pwd","password":"hidden-one","private_key_path":"hidden-two"}),
            )
            .unwrap();
        let id = row.id;
        assert_eq!(log.summaries()["rows"][0]["status"], "running");
        let mut reply = json!({"stdout":"demo","stderr":"example","exit_code":0,"output":"duplicate","other":"hidden-three"});
        reply["unknown"] = json!(b.desktop_token());
        row.finish(&Ok(reply), b.desktop_token());
        let entry = log.detail(id).unwrap().to_string();
        assert!(entry.contains("pwd") && entry.contains("demo") && entry.contains("exit_code"));
        for secret in [
            "hidden-one",
            "hidden-two",
            "hidden-three",
            "duplicate",
            b.desktop_token().unwrap(),
        ] {
            assert!(!entry.contains(secret));
        }
        assert_eq!(log.summaries()["rows"][0]["status"], "ok");
        assert!(!log.summaries().to_string().contains("pwd"));
        for _ in 0..=MAX_ROWS {
            drop(b.record("ssh_sessions_list", "", &json!({})))
        }
        assert!(log.detail(id).is_none());
        assert_eq!(log.summaries()["rows"].as_array().unwrap().len(), MAX_ROWS);
        assert_eq!(log.summaries()["rows"][0]["status"], "cancelled");
    }
    #[test]
    fn sensitive_fields_and_clear_never_resurrect_content() {
        let (b, log) = fixture();
        let row = b
            .record("ssh_read_file", "id", &json!({"path":"/demo/.env"}))
            .unwrap();
        let id = row.id;
        row.finish(&Ok(json!({"content":"sensitive-body"})), b.desktop_token());
        let entry = log.detail(id).unwrap().to_string();
        assert!(!entry.contains("sensitive-body") && !entry.contains(".env"));
        let token = b.desktop_token().unwrap();
        let reply = preview(
            &json!({"content_base64":"AAABC","stdout":token,"stderr":"Authorization: Bearer unsafe"}),
            token,
        );
        assert!(!reply.contains("AAABC") && !reply.contains(token) && !reply.contains("unsafe"));
        let row = b
            .record("ssh_exec", "id", &json!({"command":"ls"}))
            .unwrap();
        log.clear();
        drop(row);
        assert_eq!(log.summaries()["rows"], json!([]));
        assert!(McpBridge::new().activity.is_none());
    }
    #[test]
    fn metadata_filter_rejects_untrusted_history() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE events(time INTEGER,client TEXT,tool TEXT,target TEXT,status TEXT);
        INSERT INTO events VALUES(1,'0011223344556677','ssh_exec','1111222233334444','ok');
        INSERT INTO events VALUES(2,'unexpected-text','ssh_exec','1111222233334444','ok');",
        )
        .unwrap();
        let rows = history(&db).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert!(rows[0]["request"].is_null());
    }
}

#[cfg(all(test, unix))]
#[test]
fn authenticated_wire_activity_stays_in_process_only() {
    const VAR: &str = "CONCH_TEST_AUDIT_DIR";
    if let Some(temp) = std::env::var_os(VAR) {
        let db = crate::storage::workspace_path()
            .unwrap()
            .with_file_name("mcp-audit.sqlite3");
        assert!(db.starts_with(std::path::Path::new(&temp)));
        assert!(!db.exists());
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
            use tokio::io::{AsyncReadExt,AsyncWriteExt};
            use tokio_util::sync::CancellationToken;
            let activity=Activity::default();
            let bridge=McpBridge::for_desktop(super::McpMode::Stateless,Default::default(),activity.clone()).unwrap();
            let listener=tokio::net::TcpListener::bind(("127.0.0.1",0)).await.unwrap();
            let addr=listener.local_addr().unwrap();
            let stop=CancellationToken::new();
            let worker=tokio::spawn(super::serve_mcp(bridge.clone(),listener,stop.clone()));
            let v=super::latest_protocol();
            let payload=json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"ssh_sessions_list","arguments":{},"_meta":{
             "io.modelcontextprotocol/protocolVersion":v,"io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}}}).to_string();
            for ok in [false,true] {
                let token=if ok {bridge.desktop_token().unwrap()}else{"invalid"};
                let req=format!("POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nMCP-Protocol-Version: {v}\r\nMcp-Method: tools/call\r\nMcp-Name: ssh_sessions_list\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len());
                let mut socket=tokio::net::TcpStream::connect(addr).await.unwrap();
                socket.write_all(req.as_bytes()).await.unwrap();
                let mut output=String::new();
                tokio::time::timeout(std::time::Duration::from_secs(5),socket.read_to_string(&mut output)).await.unwrap().unwrap();
                if ok{assert!(output.starts_with("HTTP/1.1 200")&&output.contains("open_sessions"))}
                else{assert!(output.starts_with("HTTP/1.1 401"));assert_eq!(activity.revision(),0)}
            }
            let row=&activity.summaries()["rows"][0];
            assert_eq!(row["tool"],"ssh_sessions_list");assert_eq!(row["status"],"ok");
            assert!(activity.detail(row["id"].as_u64().unwrap()).unwrap()["response"].as_str().unwrap().contains("open_sessions"));
            assert_eq!(audit_history().unwrap()[0]["status"],"ok");
            let approval=McpBridge::for_desktop(Default::default(),super::Grant{manage:true,..Default::default()},activity.clone()).unwrap();
            let a=approval.clone();
            let call=tokio::spawn(async move{a.invoke("r_shell_ssh_connection_create",json!({"name":"demo-only","password":"hidden-fixture"})).await});
            tokio::task::yield_now().await;
            let queue=approval.approval_queue();assert_eq!(queue.len(),1);
            assert!(!queue[0].to_string().contains("hidden-fixture"));
            approval.decide(queue[0]["request"].as_str().unwrap(),false).unwrap();
            assert!(call.await.unwrap().is_err());
            assert_eq!(activity.summaries()["rows"][0]["status"],"denied");
            let disk=std::fs::read(db).unwrap();
            for needle in ["demo-only","open_sessions","hidden-fixture",bridge.desktop_token().unwrap()]{
                assert!(!disk.windows(needle.len()).any(|bytes|bytes==needle.as_bytes()));
            }
            assert!(!crate::storage::workspace_path().unwrap().exists());
            stop.cancel();worker.await.unwrap().unwrap();
        });
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "mcp::activity::authenticated_wire_activity_stays_in_process_only",
            "--nocapture",
        ])
        .env(VAR, dir.path())
        .env("HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .output()
        .unwrap();
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
