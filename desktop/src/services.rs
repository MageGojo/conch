//! A single session owns the fixed loopback FTP ports. Do not persist its secret.
use anyhow::{Result, bail, ensure};
use r_shell_core::{
    connections,
    services::{FtpSession, Service},
    storage,
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

#[derive(Default)]
pub struct Services {
    tunnel: Mutex<Option<(String, FtpSession)>>,
    installs: Mutex<()>,
}
impl Services {
    pub async fn stop(&self, id: &str) {
        let mut tunnel = self.tunnel.lock().await;
        if tunnel.as_ref().is_some_and(|(owner, _)| owner == id)
            && let Some((_, session)) = tunnel.take()
        {
            session.stop().await;
        }
    }

    pub async fn handle(&self, data: &Value) -> Result<Value> {
        let field = |name: &str| data[name].as_str().unwrap_or("");
        let id = field("id");
        let catalog = storage::load_workspace()?;
        let profile = connections::select(&catalog.connections, id, false)?;
        ensure!(
            profile.username == field("user")
                && profile.host == field("host")
                && Some(profile.port.into()) == data["port"].as_u64()
                && profile.protocol == field("protocol"),
            "连接目标改变，请重新打开服务面板"
        );
        let service = Service::new(profile, field("kind"), field("repo"))?;
        let report = match field("action") {
            "preview" => service.commands(),
            "check" => service.check(None).await?,
            "install" | "uninstall" => {
                ensure!(data["confirmed"] == true, "请在本机确认安装计划");
                let _guard = self
                    .installs
                    .try_lock()
                    .map_err(|_| anyhow::anyhow!("请等待当前安装完成"))?;
                if field("action") == "uninstall" {
                    let report = service.uninstall(field("approval")).await?;
                    if field("kind") == "ftp" {
                        self.stop(id).await;
                    }
                    report
                } else {
                    service.check(Some(field("approval"))).await?
                }
            }
            "start" => {
                let mut tunnel = self.tunnel.lock().await;
                ensure!(
                    !tunnel.as_ref().is_some_and(|(_, s)| s.running()),
                    "已有临时 FTP 会话，请先停止"
                );
                let session = service.start(field("temporary")).await?;
                *tunnel = Some((id.into(), session));
                service.commands()
            }
            "stop" => {
                self.stop(id).await;
                service.commands()
            }
            _ => bail!("未知服务操作"),
        };
        let mut result = json!(report);
        result["running"] = json!(
            self.tunnel
                .lock()
                .await
                .as_ref()
                .is_some_and(|(owner, s)| owner == id && s.running())
        );
        Ok(result)
    }
}
