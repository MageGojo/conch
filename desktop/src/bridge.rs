use anyhow::{Context, Result, bail, ensure};
use nsh_engine::HostChannel;
use r_shell_core::{
    adb, connections,
    local::LocalCollector,
    mcp,
    monitor::{self, StatsSnapshot, SystemStats},
    native_backend::{
        NativeConnectionManager,
        session::{Sessions, Target},
    },
    storage,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::Mutex};
use tokio_util::sync::CancellationToken;

struct Server {
    stop: CancellationToken,
    since: Instant,
    mode: mcp::McpMode,
    bridge: Arc<mcp::McpBridge>,
}
#[derive(Default)]
struct Desktop {
    ftp: crate::ftp::Pool,
    services: crate::services::Services,
    layout: crate::layout::Layout,
    interactive: crate::interactive::Interactive,
    transfers: crate::transfers::Transfers,
    imports: crate::imports::Imports,
    network: crate::network::Network,
    terminal: crate::terminal::Terminal,
    sessions: Sessions,
    samples: Mutex<HashMap<String, (Instant, StatsSnapshot)>>,
    local: Mutex<LocalCollector>,
    server: Mutex<Option<Server>>,
    activity: mcp::Activity,
    acp: Mutex<Option<Server>>,
    acp_activity: mcp::Activity,
    edits: Mutex<()>,
}

pub fn register(
    host: &HostChannel,
    runtime: Handle,
    appearance: tokio::sync::watch::Sender<nsh_platform_gpui::Appearance>,
) {
    let tasks = runtime.clone();
    host.handle("settings", move |call| {
        let theme = appearance.clone();
        tasks.spawn_blocking(move || {
            let result = settings(call.data());
            if let Ok(values) = &result {
                let next = scheme(values);
                theme.send_if_modified(|old| {
                    if *old == next {
                        return false;
                    }
                    *old = next;
                    true
                });
            }
            call.reply(result.map_err(|e| format!("{e:#}")));
        });
    });
    let app = Arc::new(Desktop::default());
    // Only the view that opened the PTY may receive its redraw notifications.
    let terminals = app.clone();
    let tasks = runtime.clone();
    host.handle("pty", move |mut call| {
        let state = terminals.clone();
        let data = call.take_data();
        let events = call.sender();
        tasks.spawn(async move {
            let result = state
                .interactive
                .handle(&state.sessions, text(&data, "id"), &data, events)
                .await;
            call.reply(result.map_err(|err| format!("{err:#}")));
        });
    });
    for op in [
        "importOpenSSH",
        "topology",
        "graphLayout",
        "services",
        "git",
        "office",
        "forward",
        "connections",
        "group",
        "save",
        "remove",
        "pair",
        "connect",
        "reconnect",
        "disconnect",
        "command",
        "commandHistory",
        "terminalPlatform",
        "cancelApproval",
        "stats",
        "processes",
        "list",
        "transferStatus",
        "importPlan",
        "importRun",
        "importCancel",
        "cancelTransfer",
        "upload",
        "download",
        "rename",
        "read",
        "write",
        "delete",
        "mcp",
        "acp",
    ] {
        let state = app.clone();
        let rt = runtime.clone();
        host.handle(op, move |mut call| {
            let state = state.clone();
            let data = call.take_data();
            rt.spawn(async move {
                let result = state.handle(op, &data).await;
                call.reply(result.map_err(|err| format!("{err:#}")));
            });
        });
    }
}

fn text<'a>(data: &'a Value, key: &str) -> &'a str {
    data[key].as_str().unwrap_or("")
}

impl Desktop {
    async fn handle(&self, op: &str, data: &Value) -> Result<Value> {
        let field = |key: &str| text(data, key);
        let id = field("id");
        if matches!(op, "command" | "delete")
            && let Some(prompt) = self.terminal.gate.check(op, data)?
        {
            return Ok(prompt);
        }
        match op {
            "importCancel" => {
                self.imports.cancel(data["ticket"].as_u64());
                return Ok(Value::Null);
            }
            "importPlan" | "importRun" => {
                let catalog = storage::load_workspace()?;
                let target = connections::select(&catalog.connections, id, false)?;
                if op == "importPlan" {
                    ensure!(
                        field("host") == target.host
                            && field("user") == target.username
                            && field("protocol") == target.protocol
                            && data["port"].as_u64() == Some(target.port.into()),
                        "连接已更改，请刷新"
                    );
                    return self.imports.prepare(target, field("path"), data).await;
                }
                let plan = self.imports.take(target, data)?;
                let _activity = self.network.enter_file(id);
                if target.is_ftp() {
                    return self
                        .ftp
                        .dispatch(target, op, data, &self.transfers, Some(&plan))
                        .await;
                }
                let batch = &plan;
                return self
                    .sessions
                    .run(id, false, |m| async move {
                        self.transfers
                            .import(id, batch, crate::transfers::Destination::Session(&m))
                            .await
                    })
                    .await;
            }
            "importOpenSSH" => {
                let fallback = std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .unwrap_or_default();
                let file = std::path::Path::new(field("path"));
                return r_shell_core::openssh::import(file, &fallback, data["approval"].as_str());
            }
            "git" => {
                let action = field("action");
                ensure!(
                    matches!(action, "status" | "refs") || data["confirmed"] == true,
                    "请先核对 Git 仓库和操作"
                );
                return Ok(json!(
                    r_shell_core::git::run(
                        id,
                        action,
                        field("local"),
                        field("remote"),
                        field("branch")
                    )
                    .await?
                ));
            }
            "services" => return self.services.handle(data).await,
            "graphLayout" => return self.layout.update(data),
            "topology" => {
                let mut graph = self.network.snapshot(&self.sessions).await;
                for (key, status) in self.ftp.states().await {
                    graph["state"][key] = json!(status);
                }
                return Ok(graph);
            }
            "office" => return self.network.office(data).await,
            "forward" => return self.network.forward(&self.sessions, data).await,
            "cancelApproval" => {
                if let Some(token) = data["token"].as_u64() {
                    self.terminal.gate.cancel(token);
                }
                return Ok(Value::Null);
            }
            "commandHistory" => return self.terminal.recall(id, data["clear"] == true).await,
            "terminalPlatform" => {
                if !self.sessions.ids().await.iter().any(|live| live == id) {
                    return Ok(Value::Null);
                }
                let platform = self
                    .sessions
                    .run(
                        id,
                        true,
                        |m| async move { self.terminal.platform(&m, id).await },
                    )
                    .await?;
                return Ok(json!(platform));
            }
            "group" => {
                let _guard = self.edits.lock().await;
                storage::update_group(serde_json::from_value(data.clone())?)?;
                return Ok(Value::Null);
            }
            "connections" => {
                let mut states = self.sessions.snapshot().await;
                states.extend(self.ftp.states().await);
                let workspace = storage::load_workspace()?;
                let folders = r_shell_core::groups::names(&workspace);
                let list: Vec<_> = workspace
                    .connections
                    .into_iter()
                    .map(|c| {
                        let mut row = c.sanitized();
                        row["connected"] = json!(matches!(
                            states.get(&c.id).copied(),
                            Some("active" | "idle")
                        ));
                        row
                    })
                    .collect();
                return Ok(json!({"hosts":list,"folders":folders}));
            }
            "save" | "remove" => {
                let _guard = self.edits.lock().await;
                if op == "remove" {
                    connections::remove(id)?;
                    let _ = self.terminal.recall(id, true).await;
                    self.disconnect(id).await;
                    return Ok(Value::Null);
                }
                let port = field("port").parse::<u16>().context("端口应为 1–65535")?;
                let secret = |k: &str| {
                    data[k]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                };
                let tags = field("tags")
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                let saved = if id.is_empty() {
                    connections::add(connections::NewConnection {
                        name: field("name").into(),
                        host: field("host").into(),
                        port,
                        username: field("username").into(),
                        folder: field("folder").into(),
                        protocol: field("protocol").into(),
                        auth_method: field("auth").into(),
                        private_key_path: secret("key"),
                        password: secret("password"),
                        passphrase: secret("passphrase"),
                        description: field("description").into(),
                        tags,
                    })?
                } else {
                    let c = connections::update(
                        id,
                        connections::ConnectionPatch {
                            name: Some(field("name").into()),
                            host: Some(field("host").into()),
                            port: Some(port),
                            protocol: Some(field("protocol").into()),
                            username: Some(field("username").into()),
                            folder: Some(field("folder").into()),
                            auth_method: Some(field("auth").into()),
                            private_key_path: secret("key"),
                            password: secret("password"),
                            passphrase: secret("passphrase"),
                            description: Some(field("description").into()),
                            tags: Some(tags),
                        },
                    )?;
                    self.disconnect(id).await;
                    c
                };
                return Ok(json!(saved.id));
            }
            "disconnect" => {
                self.disconnect(id).await;
                return Ok(Value::Null);
            }
            "pair" => {
                tokio::time::timeout(
                    Duration::from_secs(30),
                    adb::pair(field("address"), field("code")),
                )
                .await?
                .map_err(|_| anyhow::anyhow!("配对失败，请核对配对地址和配对码"))?;
                return Ok(Value::Null);
            }
            "mcp" | "acp" => {
                let inbound = op == "acp";
                let (slot, activity, port) = if inbound {
                    (&self.acp, &self.acp_activity, mcp::acp::PORT)
                } else {
                    (&self.server, &self.activity, mcp::MCP_PORT)
                };
                match field("action") {
                    "activity" => return Ok(activity.summaries()),
                    "record" => {
                        return activity
                            .detail(data["event"].as_u64().context("缺少操作编号")?)
                            .context("记录已清除或过期");
                    }
                    "audit" => return tokio::task::spawn_blocking(mcp::audit_history).await?,
                    "clear" => {
                        activity.clear();
                        return Ok(activity.summaries());
                    }
                    _ => {}
                }
                let requested: mcp::McpMode = match data.get("mode") {
                    None => mcp::McpMode::Compatible,
                    Some(value) => serde_json::from_value(value.clone())?,
                };
                let mut server = slot.lock().await;
                if server
                    .as_ref()
                    .is_some_and(|s| s.stop.is_cancelled() || !s.bridge.active())
                {
                    server.take();
                }
                match field("action") {
                    "start" if server.is_none() => {
                        let mut grant: mcp::Grant = if let Some(v) = data.get("grant") {
                            serde_json::from_value(v.clone())?
                        } else {
                            mcp::Grant::default()
                        };
                        if inbound {
                            grant.manage = false;
                            grant.adhoc = false;
                            grant.client = format!(
                                "acp.{}",
                                grant.client.chars().take(60).collect::<String>()
                            );
                        }
                        let bridge =
                            mcp::McpBridge::for_desktop(requested, grant, activity.clone())?;
                        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
                        let stop = CancellationToken::new();
                        *server = Some(Server {
                            stop: stop.clone(),
                            since: Instant::now(),
                            mode: requested,
                            bridge: bridge.clone(),
                        });
                        tokio::spawn(async move {
                            let result = if inbound {
                                mcp::acp::serve(bridge, listener, stop.clone()).await
                            } else {
                                mcp::serve_mcp(bridge, listener, stop.clone()).await
                            };
                            if let Err(e) = result {
                                eprintln!("Service: {e}");
                            }
                            stop.cancel();
                        });
                    }
                    "config" if inbound => {
                        let token = server
                            .as_ref()
                            .and_then(|s| s.bridge.desktop_token())
                            .context("请先启动 ACP")?;
                        return Ok(
                            json!({"command":std::env::current_exe()?,"args":["--acp-stdio"],"env":{"CONCH_ACP_TOKEN":token}}),
                        );
                    }
                    "copyToken" => {
                        return Ok(json!(
                            server
                                .as_ref()
                                .and_then(|s| s.bridge.desktop_token())
                                .context("服务未运行")?
                        ));
                    }
                    "approve" | "deny" => server
                        .as_ref()
                        .context("授权已失效")?
                        .bridge
                        .decide(field("request"), field("action") == "approve")?,
                    "stop" => {
                        if let Some(s) = server.take() {
                            s.bridge.revoke();
                            s.stop.cancel();
                        }
                    }
                    _ => {}
                }
                let active = server.as_ref();
                if field("action") == "pulse" {
                    return Ok(
                        json!({"running":active.is_some(),"revision":activity.revision(),"waiting":active.map_or(0,|s|s.bridge.approval_queue().len())}),
                    );
                }
                return Ok(json!({
                    "running":active.is_some(),
                    "revision":activity.revision(),
                    "uptime":active.map(|s|s.since.elapsed().as_secs()),
                    "mode":active.map_or(requested,|s|s.mode),
                    "protocol":if inbound{"ACP v1"}else{mcp::latest_protocol()},"url":if inbound{"stdio"}else{mcp::MCP_ENDPOINT},
                    "grant":active.map(|s|s.bridge.grant()),
                    "pending":active.map(|s|s.bridge.approval_queue()).unwrap_or_default(),
                    "tools":active.map_or_else(mcp::RShellMcpServer::tool_catalog,|s|s.bridge.catalog()),
                }));
            }
            "command" if id.is_empty() => {
                return self.terminal.local(field("command"), field("cwd")).await;
            }
            "command" => {
                // Only read-only probes are retryable; never rerun the user's command.
                return self
                    .sessions
                    .run_saved(id, false, |m| {
                        self.terminal.remote(m, id, field("command"), field("cwd"))
                    })
                    .await;
            }
            "processes" => return Ok(crate::terminal_pane::processes(&self.sessions, id).await),
            "list" if id.is_empty() => {
                let path = field("path").to_owned();
                return tokio::task::spawn_blocking(move || {
                    crate::terminal_pane::local_list(&path)
                })
                .await?;
            }
            "stats" if id.is_empty() => {
                return Ok(self.metrics("", self.local.lock().await.snapshot()).await);
            }
            _ => {}
        }
        ensure!(!id.is_empty(), "请先选择连接");
        if matches!(
            op,
            "connect"
                | "reconnect"
                | "list"
                | "read"
                | "write"
                | "rename"
                | "delete"
                | "upload"
                | "download"
        ) {
            let workspace = storage::load_workspace()?;
            let c = connections::select(&workspace.connections, id, false)?;
            if c.is_ftp() {
                let _activity = self.network.enter_file(id);
                return self.ftp.dispatch(c, op, data, &self.transfers, None).await;
            }
        }
        if matches!(op, "connect" | "reconnect") {
            if op == "reconnect" {
                self.interactive.close(id).await;
                self.network.detach(id).await;
            }
            self.sessions
                .open(id, Target::saved(id)?, op == "reconnect")
                .await?;
            return Ok(Value::Null);
        }
        if op == "stats" {
            let sample = self
                .sessions
                .run_saved(id, true, |m| async move {
                    tokio::time::timeout(Duration::from_secs(14), m.fetch_system_snapshot(id))
                        .await
                        .context("connection timed out collecting stats")?
                })
                .await?;
            return Ok(self.metrics(id, sample).await);
        }
        if op == "transferStatus" {
            return Ok(self.transfers.progress(id));
        }
        if op == "cancelTransfer" {
            self.transfers.cancel(id);
            return Ok(Value::Null);
        }
        let _file_operation = self.network.enter_file(id);
        if matches!(op, "upload" | "download") {
            use r_shell_core::native_backend::transfer::Direction;
            let direction = if op == "upload" {
                Direction::Upload
            } else {
                Direction::Download
            };
            return self
                .transfers
                .run(&self.sessions, id, direction, data)
                .await;
        }
        self.sessions
            .run_saved(id, matches!(op, "list" | "read"), |m| {
                remote(m, id, op, data)
            })
            .await
    }

    async fn disconnect(&self, id: &str) {
        self.services.stop(id).await;
        self.interactive.close(id).await;
        self.transfers.cancel(id);
        self.network.detach(id).await;
        self.ftp.close(id).await;
        self.sessions.close(id).await;
        self.terminal.forget_shell(id).await;
        self.samples.lock().await.remove(id);
    }

    async fn metrics(&self, id: &str, current: StatsSnapshot) -> Value {
        let mut samples = self.samples.lock().await;
        let prev = samples.get(id);
        let stats = SystemStats::from_samples(
            prev.map(|p| &p.1),
            &current,
            prev.map_or(1.0, |p| p.0.elapsed().as_secs_f64()),
        );
        let cpu_available = current.cpu_percent_direct.is_some()
            || (current.cpu.is_some() && prev.is_some_and(|(_, old)| old.cpu.is_some()));
        let net_available =
            prev.is_some() && (current.net_rx_bytes > 0 || current.net_tx_bytes > 0);
        samples.insert(id.to_owned(), (Instant::now(), current));
        json!({"os":stats.os,"cores":stats.cpu_cores,"cpu":cpu_available.then_some(stats.cpu_percent),"memory":stats.mem_percent,
            "disk":stats.disk_percent,"uptime":monitor::format_uptime(stats.uptime_secs),
            "ram":monitor::format_kb_pair(stats.mem_used_kb,stats.mem_total_kb),
            "space":monitor::format_kb_pair(stats.disk_used_kb,stats.disk_total_kb),
            "load":stats.load1,"swap":stats.swap_percent,
            "swapSize":monitor::format_kb_pair(stats.swap_used_kb,stats.swap_total_kb),
            "rxRate":net_available.then_some(stats.net_rx_per_sec),
            "txRate":net_available.then_some(stats.net_tx_per_sec),
            "rx":net_available.then(||monitor::format_rate(stats.net_rx_per_sec)),
            "tx":net_available.then(||monitor::format_rate(stats.net_tx_per_sec)),
            "volumes":stats.disks.iter().map(|d|json!({"name":d.mount,"used":d.percent(),"space":monitor::format_kb_pair(d.total_kb.saturating_sub(d.used_kb),d.total_kb)})).collect::<Vec<_>>()})
    }
}

async fn remote(
    m: Arc<NativeConnectionManager>,
    id: &str,
    op: &str,
    data: &Value,
) -> Result<Value> {
    let field = |key: &str| text(data, key);
    let path = field("path");
    match op {
        "list" => {
            let root = m
                .sftp_realpath(id, if path.is_empty() { "." } else { path })
                .await?;
            let mut entries = m.sftp_list(id, &root).await?;
            entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
            Ok(
                json!({"root":root,"files":entries.iter().filter(|e|e.name!="."&&e.name!="..")
                .map(|e|json!({"name":e.name,"dir":e.is_dir,"link":e.is_symlink,"size":e.size,"mode":e.permissions,"modified":e.modified_unix,"owner":e.owner})).collect::<Vec<_>>()}),
            )
        }
        "rename" => {
            m.sftp_rename(id, path, field("to")).await?;
            Ok(Value::Null)
        }
        "delete" => {
            m.sftp_delete(id, path).await?;
            Ok(Value::Null)
        }
        "read" => Ok(json!(String::from_utf8(
            m.read_file_to_memory(id, path).await?
        )?)),
        "write" => Ok(json!(
            m.write_file_from_bytes(id, path, field("content").as_bytes())
                .await?
        )),
        _ => bail!("未知操作"),
    }
}

pub(crate) fn scheme(values: &Value) -> nsh_platform_gpui::Appearance {
    if values["theme"] == "light" {
        nsh_platform_gpui::Appearance::Light
    } else {
        nsh_platform_gpui::Appearance::Dark
    }
}

fn normalized_settings(data: &Value) -> Value {
    json!({
        "theme": if data["theme"] == "light" { "light" } else { "dark" },
        "seconds": data["seconds"].as_u64().unwrap_or(3).clamp(1,60),
        "font": data["font"].as_u64().unwrap_or(14).clamp(11,24),
        "autoMcp": data["autoMcp"] == true,
        "mcpMode": if data["mcpMode"] == "stateless" { "stateless" } else { "compatible" },
    })
}

fn settings_file(path: &std::path::Path, data: &Value) -> Result<Value> {
    if data["save"] == true {
        let values = normalized_settings(data);
        std::fs::create_dir_all(path.parent().context("missing settings directory")?)?;
        std::fs::write(path, serde_json::to_vec(&values)?)?;
        return Ok(values);
    }
    let saved = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(e.into()),
    };
    Ok(normalized_settings(&saved))
}

pub(crate) fn settings(data: &Value) -> Result<Value> {
    let path = storage::workspace_path()?.with_file_name("desktop-settings.json");
    settings_file(&path, data)
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn theme_round_trips_and_older_settings_default_to_dark() {
        let root = std::env::temp_dir().join(format!("conch-theme-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("test.json");
        let old = json!({"seconds": 5, "font": 18, "autoMcp": true});
        std::fs::write(&path, old.to_string()).unwrap();
        let mut values = settings_file(&path, &Value::Null).unwrap();
        assert_eq!(values["theme"], "dark");
        values["theme"] = json!("light");
        values["mcpMode"] = json!("stateless");
        values["save"] = json!(true);
        settings_file(&path, &values).unwrap();
        assert_eq!(
            settings_file(&path, &Value::Null).unwrap(),
            json!({
                "theme": "light", "seconds": 5, "font": 18, "autoMcp": true, "mcpMode":"stateless"
            })
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

#[cfg(test)]
mod terminal_gate_tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn only_positive_confirmation_can_remove_a_disposable_fixture() {
        let host = Desktop::default();
        let dir = tempfile::tempdir().unwrap();
        for (verb, name) in [("rm", "test file"), ("rmdir", "test folder")] {
            let p = dir.path().join(name);
            if verb == "rm" {
                std::fs::write(&p, "test").unwrap();
            } else {
                std::fs::create_dir(&p).unwrap();
            }
            let command = format!("{verb} {}", shlex::try_quote(p.to_str().unwrap()).unwrap());
            let mut req = json!({"id":"", "cwd":dir.path(), "command":command});
            let first = host.handle("command", &req).await.unwrap();
            assert!(p.exists());
            req["approval"] = first["confirmation"].clone();
            let result = host.handle("command", &req).await.unwrap();
            assert_eq!(result["code"], 0, "{result}");
            assert!(!p.exists());
            assert!(host.handle("command", &req).await.is_err());
        }
    }

    #[tokio::test]
    async fn delete_prompt_precedes_any_connection_or_execution() {
        let host = Desktop::default();
        for (op, mut req) in [
            (
                "command",
                json!({"command":"rm -r demo","cwd":"/fixture","id":""}),
            ),
            (
                "command",
                json!({"command":"del example","id":"unavailable"}),
            ),
            ("delete", json!({"path":"/fixture/demo","id":"unavailable"})),
        ] {
            let first = host.handle(op, &req).await.unwrap();
            let token = first["confirmation"].as_u64().unwrap();
            host.handle("cancelApproval", &json!({"token":token}))
                .await
                .unwrap();
            req["approval"] = json!(token);
            assert!(host.handle(op, &req).await.is_err());
        }
        assert!(host.sessions.ids().await.is_empty());
    }
}

#[cfg(test)]
mod monitor_tests {
    use super::*;

    #[tokio::test]
    async fn unavailable_samples_do_not_report_fabricated_zero_usage() {
        let desktop = Desktop::default();
        let current = desktop.metrics("remote", StatsSnapshot::default()).await;
        assert!(current["cpu"].is_null() && current["rx"].is_null());
        let real = desktop
            .metrics(
                "remote",
                StatsSnapshot {
                    cpu_percent_direct: Some(0.),
                    ..Default::default()
                },
            )
            .await;
        assert_eq!(real["cpu"], 0.);
    }
}
