//! Inbound Agent Client Protocol v1. The external client starts our stdio
//! adapter. Only the desktop holds target grants and approves mutations.
use super::McpBridge;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

pub const PORT: u16 = 9124;
const MAX_FRAME: usize = 1024 * 1024;
const HELP: &str = "Conch · /tools, /connections, /sessions, /open <connection_id>, /stats <session_id>, /close <session_id>. For other granted tools send a text block containing JSON: {\"tool\":\"ssh_list_dir\",\"arguments\":{\"session_id\":\"...\",\"path\":\".\"}}. Free text is never evaluated as a shell command.";

/// Only protocol frames go to stdout. No AI process or shell is launched.
/// A dedicated stdin thread can be abandoned if the desktop revokes access.
pub fn stdio() -> Result<()> {
    use std::io::{Read, Write};
    let token = zeroize::Zeroizing::new(
        std::env::var("CONCH_ACP_TOKEN")
            .context("configure CONCH_ACP_TOKEN from the desktop ACP panel")?,
    );
    ensure!(
        (32..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
        "invalid ACP credential"
    );
    let mut stream = std::net::TcpStream::connect_timeout(
        &([127, 0, 0, 1], PORT).into(),
        Duration::from_secs(4),
    )
    .context("enable the desktop ACP service first")?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    writeln!(stream, "Bearer {}", token.as_str())?;
    let mut ack = [0u8; 3];
    stream
        .read_exact(&mut ack)
        .context("desktop ACP authorization rejected")?;
    ensure!(ack == *b"OK\n", "invalid ACP endpoint");
    stream.set_read_timeout(None)?;
    let mut upstream = stream.try_clone()?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut upstream);
        let _ = upstream.shutdown(std::net::Shutdown::Write);
    });
    let mut output = std::io::stdout().lock();
    let mut buf = [0; 32768];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        output.write_all(&buf[..n])?;
        output.flush()?;
    }
}

async fn line(reader: &mut (impl AsyncBufRead + Unpin), limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let n = reader
        .take((limit + 1) as u64)
        .read_until(b'\n', &mut data)
        .await?;
    ensure!(
        n > 0 && n <= limit && data.last() == Some(&b'\n'),
        "invalid or incomplete ACP frame"
    );
    Ok(data)
}
async fn send(w: &mut (impl AsyncWrite + Unpin), v: Value) -> Result<()> {
    let mut b = serde_json::to_vec(&v)?;
    b.push(b'\n');
    timeout(Duration::from_secs(10), w.write_all(&b)).await??;
    Ok(())
}
fn reply(id: &Value, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":value})
}
fn error(id: &Value, code: i32, msg: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}})
}
fn update(session: &str, body: Value) -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":body}})
}
fn answer(session: &str, body: &str) -> Value {
    update(
        session,
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":body}}),
    )
}

fn parse(prompt: &Value) -> Result<(String, Value)> {
    let blocks = prompt.as_array().context("expected a text block")?;
    ensure!(
        blocks.len() == 1 && blocks[0]["type"] == "text",
        "send exactly one text block"
    );
    let s = blocks[0]["text"].as_str().context("missing prompt")?.trim();
    let (cmd, arg) = s.split_once(' ').unwrap_or((s, ""));
    let arg = arg.trim();
    let pair = match cmd {
        "/help" | "/tools" | "/connections" | "/sessions" if arg.is_empty() => match cmd {
            "/connections" => ("r_shell_ssh_connections_list", json!({})),
            "/sessions" => ("ssh_sessions_list", json!({})),
            _ => ("/tools", json!({})),
        },
        "/open" if !arg.is_empty() => ("ssh_session_open", json!({"connection":arg})),
        "/stats" if !arg.is_empty() => ("ssh_stats", json!({"session_id":arg})),
        "/close" if !arg.is_empty() => ("ssh_session_close", json!({"session_id":arg})),
        _ => {
            let mut value: Value = serde_json::from_str(s).context(HELP)?;
            let args = value
                .get_mut("arguments")
                .map(Value::take)
                .unwrap_or(json!({}));
            ensure!(args.is_object(), "arguments must be an object");
            return Ok((value["tool"].as_str().context(HELP)?.to_owned(), args));
        }
    };
    Ok((pair.0.to_owned(), pair.1))
}

// Separate reader task so a prompt completing never drops a partially read line.
async fn peer(socket: TcpStream, b: Arc<McpBridge>) -> Result<()> {
    let (rx, mut w) = socket.into_split();
    let mut r = BufReader::new(rx);
    let header =
        zeroize::Zeroizing::new(timeout(Duration::from_secs(3), line(&mut r, 320)).await??);
    ensure!(
        b.access.authentic(std::str::from_utf8(&header)?.trim_end()),
        "unauthorized"
    );
    w.write_all(b"OK\n").await?;
    let (tx, mut incoming) = tokio::sync::mpsc::channel(4);
    let reader = async move {
        while let Ok(bytes) = line(&mut r, MAX_FRAME).await {
            if tx
                .send(serde_json::from_slice::<Value>(&bytes))
                .await
                .is_err()
            {
                break;
            }
        }
    };
    let protocol = async {
        let mut initialized = false;
        let mut session = String::new();
        let mut seq = 0u64;
        while let Some(frame) = incoming.recv().await {
            let Ok(v) = frame else {
                send(&mut w, error(&Value::Null, -32700, "invalid JSON")).await?;
                continue;
            };
            let id = &v["id"];
            if v["jsonrpc"] != "2.0" || v["method"].as_str().is_none() {
                send(&mut w, error(id, -32600, "invalid request")).await?;
                continue;
            }
            if id.is_null() {
                continue;
            }
            let p = &v["params"];
            let result = match v["method"].as_str().unwrap_or_default() {
                "initialize" if p["protocolVersion"].as_u64().is_none() => {
                    error(id, -32602, "protocolVersion required")
                }
                "initialize" if !initialized => {
                    initialized = true;
                    reply(
                        id,
                        json!({"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"conch","version":env!("CARGO_PKG_VERSION")},"authMethods":[]}),
                    )
                }
                _ if !initialized => error(id, -32002, "initialize first"),
                "session/new" => {
                    session = uuid::Uuid::new_v4().to_string();
                    let result = reply(id, json!({"sessionId":session}));
                    send(&mut w, result).await?;
                    send(&mut w,update(&session,json!({"sessionUpdate":"available_commands_update","availableCommands":[
                 {"name":"tools","description":"List granted tools and usage"},
                 {"name":"connections","description":"List allowed connections"},
                 {"name":"sessions","description":"List open SSH sessions"},
                 {"name":"open","description":"Open a granted connection","input":{"hint":"connection_id"}},
                 {"name":"stats","description":"Read system statistics","input":{"hint":"session_id"}},
                 {"name":"close","description":"Close an SSH session","input":{"hint":"session_id"}}]}))).await?;
                    continue;
                }
                "session/prompt" if session.is_empty() || p["sessionId"] != session => {
                    error(id, -32602, "unknown session")
                }
                "session/prompt" => {
                    let (tool, args) = match parse(&p["prompt"]) {
                        Ok(pair) => pair,
                        Err(_) => {
                            send(&mut w, error(id, -32602, HELP)).await?;
                            continue;
                        }
                    };
                    if tool == "/tools" {
                        let help = json!({"usage":HELP,"tools":b.catalog()});
                        send(&mut w, answer(&session, &help.to_string())).await?;
                        send(&mut w, reply(id, json!({"stopReason":"end_turn"}))).await?;
                        continue;
                    }
                    if !b.catalog().iter().any(|(n, _)| *n == tool) {
                        send(&mut w, error(id, -32602, "tool not granted; use /tools")).await?;
                        continue;
                    }
                    seq += 1;
                    let call_id = seq.to_string();
                    send(&mut w,update(&session,json!({"sessionUpdate":"tool_call","toolCallId":call_id,"title":tool,"status":"in_progress","kind":"other"}))).await?;
                    let invoke = b.invoke(&tool, args);
                    tokio::pin!(invoke);
                    let outcome = loop {
                        tokio::select! {
                            biased;
                            frame=incoming.recv()=>{
                                let Some(frame)=frame else{return Ok::<(),anyhow::Error>(())};
                                let Ok(msg)=frame else {send(&mut w,error(&Value::Null,-32700,"invalid JSON")).await?;continue};
                                if msg["jsonrpc"]=="2.0"&&msg["method"]=="session/cancel"&&msg["params"]["sessionId"]==session&&msg["id"].is_null(){break None}
                                if !msg["id"].is_null(){send(&mut w,error(&msg["id"],-32001,"turn in progress")).await?;}
                            }
                            res=&mut invoke=>break Some(res)
                        }
                    };
                    let (ok, reason, content) = match outcome {
                        None => (false, "cancelled", None),
                        Some(Err(e)) => (
                            false,
                            "end_turn",
                            Some(
                                json!({"success":false,"error":super::preview_text(&e.to_string())}),
                            ),
                        ),
                        Some(Ok(v)) => (v["success"] != false, "end_turn", Some(v)),
                    };
                    send(&mut w,update(&session,json!({"sessionUpdate":"tool_call_update","toolCallId":call_id,"status":if ok{"completed"}else{"failed"}}))).await?;
                    if let Some(content) = content {
                        let data = content.to_string();
                        for chunk in text_chunks(&data) {
                            send(&mut w, answer(&session, chunk)).await?;
                        }
                    }
                    reply(id, json!({"stopReason":reason}))
                }
                _ => error(id, -32601, "method not supported"),
            };
            send(&mut w, result).await?;
        }
        Ok(())
    };
    // EOF may immediately follow a final request in a piped client. Drain
    // complete frames before closing, while cancelling a disconnected turn.
    tokio::pin!(protocol);
    tokio::select! {r=&mut protocol=>r,_=reader=>protocol.await}
}
fn text_chunks(s: &str) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut n = rest.len().min(32768);
        while !rest.is_char_boundary(n) {
            n -= 1
        }
        let (first, next) = rest.split_at(n);
        rest = next;
        Some(first)
    })
}

pub async fn serve(
    bridge: Arc<McpBridge>,
    listener: TcpListener,
    stop: CancellationToken,
) -> Result<()> {
    ensure!(
        !bridge.access.token_only,
        "MCP credentials cannot serve ACP"
    );
    ensure!(listener.local_addr()?.ip().is_loopback(), "loopback only");
    let worker = bridge.clone();
    let accept = async {
        loop {
            let (s, addr) = listener.accept().await?;
            if addr.ip().is_loopback() {
                let _ = peer(s, worker.clone()).await;
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let result = tokio::select! {
        _=stop.cancelled()=>Ok(()),
        _=bridge.access.revoked.cancelled()=>Ok(()),
        _=bridge.access.expired()=>Ok(()),
        v=accept=>v,
    };
    bridge.revoke();
    bridge.sweep().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn free_text_is_not_a_shell_or_an_agent_command() {
        for s in [
            "pwd",
            "rm file",
            "/open",
            "/unknown",
            "/sessions now",
            "{not-json}",
        ] {
            assert!(parse(&json!([{"type":"text","text":s}])).is_err());
        }
        let (tool, args) = parse(&json!([{"type":"text","text":"/open fixture"}])).unwrap();
        assert_eq!(tool, "ssh_session_open");
        assert_eq!(args, json!({"connection":"fixture"}));
        let long = "数据".repeat(20000);
        assert_eq!(text_chunks(&long).collect::<String>(), long);
    }
    #[tokio::test]
    async fn inbound_role_authentication_session_binding_and_revocation() {
        let bridge =
            McpBridge::for_desktop(Default::default(), Default::default(), Default::default())
                .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        let worker = tokio::spawn(serve(bridge.clone(), listener, stop.clone()));
        let mut bad = TcpStream::connect(address).await.unwrap();
        bad.write_all(b"Bearer invalid\n").await.unwrap();
        assert!(bad.read_u8().await.is_err());
        let mut c = BufReader::new(TcpStream::connect(address).await.unwrap());
        c.get_mut()
            .write_all(format!("Bearer {}\n", bridge.desktop_token().unwrap()).as_bytes())
            .await
            .unwrap();
        assert_eq!(line(&mut c, 32).await.unwrap(), b"OK\n");
        async fn receive(c: &mut BufReader<TcpStream>) -> Value {
            serde_json::from_slice(
                &timeout(Duration::from_secs(3), line(c, MAX_FRAME))
                    .await
                    .unwrap()
                    .unwrap(),
            )
            .unwrap()
        }
        send(
            c.get_mut(),
            json!({"jsonrpc":"2.0","id":1,"method":"session/new"}),
        )
        .await
        .unwrap();
        assert_eq!(receive(&mut c).await["error"]["code"], -32002);
        send(
            c.get_mut(),
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":1}}),
        )
        .await
        .unwrap();
        assert_eq!(receive(&mut c).await["result"]["protocolVersion"], 1);
        send(c.get_mut(),json!({"jsonrpc":"2.0","id":3,"method":"session/new","params":{"cwd":"/","mcpServers":[]}})).await.unwrap();
        let session = receive(&mut c).await["result"]["sessionId"].clone();
        assert!(session.is_string());
        assert_eq!(
            receive(&mut c).await["params"]["update"]["sessionUpdate"],
            "available_commands_update"
        );
        for (id, sid, body) in [
            (4, json!("stale"), "/sessions"),
            (5, session.clone(), r#"{"tool":"ssh_exec","arguments":{}}"#),
            (6, session, "/tools"),
        ] {
            send(c.get_mut(),json!({"jsonrpc":"2.0","id":id,"method":"session/prompt","params":{"sessionId":sid,"prompt":[{"type":"text","text":body}]}})).await.unwrap();
            let result = receive(&mut c).await;
            if id < 6 {
                assert!(result["error"].is_object())
            } else {
                let message = &result["params"]["update"]["content"]["text"];
                assert!(message.as_str().unwrap().contains("ssh_sessions_list"));
                assert_eq!(receive(&mut c).await["result"]["stopReason"], "end_turn");
            }
        }
        stop.cancel();
        worker.await.unwrap().unwrap();
        assert!(!bridge.active());
        assert!(c.read_u8().await.is_err());
    }
}
