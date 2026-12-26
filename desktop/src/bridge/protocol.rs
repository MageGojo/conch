//! The two listeners share a lifecycle, never credentials or target grants.
use super::{Desktop, text};
use anyhow::{Context, Result, ensure};
use r_shell_core::mcp::{self, DesktopGrants, McpBridge, McpMode, Protocol};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};
use tokio_util::sync::CancellationToken;

struct Server {
    stop: CancellationToken,
    since: Instant,
    mode: McpMode,
    bridge: Arc<McpBridge>,
    worker: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.bridge.revoke();
        self.stop.cancel();
    }
}

#[derive(Default)]
pub(super) struct Controller {
    active: Mutex<Option<Server>>,
    activity: mcp::Activity,
}

impl Controller {
    async fn launch(
        &self,
        protocol: Protocol,
        data: &Value,
        store: DesktopGrants,
        restoring: bool,
    ) -> Result<Server> {
        let inbound = protocol == Protocol::Acp;
        let port = if inbound {
            mcp::acp::PORT
        } else {
            mcp::MCP_PORT
        };
        // Bind before persisting: a port conflict must not replace a credential.
        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .with_context(|| format!("本机服务端口 {port} 不可用"))?;
        let activity = self.activity.clone();
        let manual = matches!(text(data, "action"), "start" | "launchAtLogin");
        let (mode, bridge) = if restoring {
            tokio::task::spawn_blocking(move || {
                let restored = store.resume(activity, manual && !inbound)?;
                ensure!(inbound || restored.1.token_only(),
                    "旧版令牌尚未扩大权限。点击「恢复 MCP」沿用原令牌开放全部工具，或撤销后重新创建。");
                if manual {
                    store.set_auto_start(true)?;
                }
                Ok::<_, anyhow::Error>(restored)
            })
            .await??
        } else {
            ensure!(manual, "未授权，不能自动开启");
            let mut grant: mcp::Grant = match data.get("grant") {
                Some(v) => serde_json::from_value(v.clone())?,
                None => Default::default(),
            };
            if inbound {
                grant.manage = false;
                grant.adhoc = false;
                grant.client = format!("acp.{}", grant.client.chars().take(60).collect::<String>());
            }
            let mode = mode(data)?;
            let bridge = tokio::task::spawn_blocking(move || {
                if !inbound {
                    store.start_mcp(mode, grant.client, grant.minutes, activity)
                } else if grant.minutes == 0 {
                    store.create(mode, grant, activity)
                } else {
                    McpBridge::for_desktop(mode, grant, activity)
                }
            })
            .await??;
            (mode, bridge)
        };
        let stop = CancellationToken::new();
        let done = stop.clone();
        let running = bridge.clone();
        let worker = tokio::spawn(async move {
            let result = if inbound {
                mcp::acp::serve(running, listener, done.clone()).await
            } else {
                mcp::serve_mcp(running, listener, done.clone()).await
            };
            if let Err(e) = result {
                eprintln!("Service: {e}");
            }
            done.cancel();
        });
        Ok(Server {
            stop,
            since: Instant::now(),
            mode,
            bridge,
            worker,
        })
    }

    async fn shutdown(slot: &mut Option<Server>) {
        if let Some(mut s) = slot.take() {
            s.bridge.revoke();
            s.stop.cancel();
            if tokio::time::timeout(Duration::from_secs(2), &mut s.worker)
                .await
                .is_err()
            {
                s.worker.abort();
            }
        }
    }
}

fn mode(data: &Value) -> Result<McpMode> {
    Ok(match data.get("mode") {
        Some(v) => serde_json::from_value(v.clone())?,
        None => McpMode::Compatible,
    })
}

impl Desktop {
    pub(super) async fn protocol(&self, inbound: bool, data: &Value) -> Result<Value> {
        let (controller, protocol) = if inbound {
            (&self.acp, Protocol::Acp)
        } else {
            (&self.mcp, Protocol::Mcp)
        };
        let activity = &controller.activity;
        let action = text(data, "action");
        match action {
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
        let mut slot = controller.active.lock().await;
        if slot
            .as_ref()
            .is_some_and(|s| s.stop.is_cancelled() || s.worker.is_finished() || !s.bridge.active())
        {
            Controller::shutdown(&mut slot).await;
        }
        if action == "pulse" {
            return Ok(
                json!({"running":slot.is_some(),"revision":activity.revision(),"waiting":slot.as_ref().map_or(0,|s|s.bridge.approval_queue().len())}),
            );
        }
        let store = DesktopGrants::system(protocol)?;
        let mut warning = None;
        let result: Result<()> = async {
            match action {
                "start" | "restore" if slot.is_none() => {
                    let saved = store.auto_start()?;
                    if action == "start" || saved == Some(true) {
                        let is_new_persistent = saved.is_none()
                            && data
                                .get("grant")
                                .and_then(|g| g.get("minutes"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                == 0;
                        *slot = Some(
                            controller
                                .launch(protocol, data, store, saved.is_some())
                                .await?,
                        );
                        if saved == Some(true) || is_new_persistent {
                            crate::autostart::ensure_enabled();
                        }
                    }
                }
                "stop" => {
                    // Pausing the listener in the current session keeps the permanent
                    // token and its boot/startup auto-restore intact until explicitly toggled or revoked.
                    Controller::shutdown(&mut slot).await;
                }
                "revoke" => {
                    Controller::shutdown(&mut slot).await;
                    tokio::task::spawn_blocking(move || store.forget()).await??;
                }
                "auto" => {
                    let enabled = data["enabled"].as_bool().context("缺少启动选项")?;
                    store.set_auto_start(enabled)?;
                    if enabled {
                        crate::autostart::ensure_enabled();
                    }
                }
                "launchAtLogin" => {
                    let enabled = data["enabled"].as_bool().context("缺少开机自启动选项")?;
                    crate::autostart::set_enabled(enabled)?;
                    if enabled {
                        if store.auto_start()?.is_some() {
                            store.set_auto_start(true)?;
                            if slot.is_none() {
                                *slot = Some(
                                    controller
                                        .launch(protocol, data, store, true)
                                        .await?,
                                );
                            }
                        } else if !inbound && slot.is_none() {
                            // Mint a permanent MCP token immediately so boot auto-start works out of the box.
                            let mint_req = json!({
                                "action": "start",
                                "mode": data.get("mode").cloned().unwrap_or_else(|| json!("compatible")),
                                "grant": { "client": "local", "minutes": 0 }
                            });
                            *slot = Some(
                                controller
                                    .launch(protocol, &mint_req, store, false)
                                    .await?,
                            );
                        }
                    }
                }
                "approve" | "deny" => slot
                    .as_ref()
                    .context("授权已失效")?
                    .bridge
                    .decide(text(data, "request"), action == "approve")?,
                _ => {}
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            warning = Some(format!("{err:#}"));
        }
        let active = slot.as_ref();
        if action == "copyToken" || (action == "config" && inbound) {
            let token = match active.and_then(|s| s.bridge.desktop_token().map(str::to_owned)) {
                Some(live) => live,
                None => DesktopGrants::system(protocol)?
                    .saved_token()?
                    .map(|z| z.as_str().to_owned())
                    .context("请先启动服务以生成永久令牌")?,
            };
            if action == "config" {
                return Ok(
                    json!({"command":std::env::current_exe()?,"args":["--acp-stdio"],"env":{"CONCH_ACP_TOKEN":token}}),
                );
            }
            return Ok(json!(token));
        }
        let saved = DesktopGrants::system(protocol)?
            .auto_start()
            .unwrap_or_else(|err| {
                warning = Some(err.to_string());
                Some(false)
            });
        Ok(json!({
            "running":active.is_some(),"saved":saved.is_some(),"autoStart":saved.unwrap_or(false),
            "launchAtLogin":crate::autostart::is_enabled(),"warning":warning,
            "revision":activity.revision(),
            "uptime":active.map(|s|s.since.elapsed().as_secs()),
            "mode":active.map_or(mode(data)?,|s|s.mode),
            "protocol":if inbound{"ACP v1"}else{mcp::latest_protocol()},"url":if inbound{"stdio"}else{mcp::MCP_ENDPOINT},
            "grant":active.map(|s|s.bridge.grant()),
            "pending":active.map(|s|s.bridge.approval_queue()).unwrap_or_default(),
            "tools":active.map_or_else(mcp::RShellMcpServer::tool_catalog,|s|s.bridge.catalog()),
        }))
    }
}
