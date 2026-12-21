//! Live desktop network resources. Ownership, not a saved preference, controls listeners.
use anyhow::{Context, Result, bail, ensure};
use r_shell_core::{
    native_backend::{forward::Forward, session::Sessions},
    office::Office,
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Mutex as SyncMutex};
use tokio::sync::Mutex;

struct Route {
    owner: String,
    destination: String,
    port: u16,
    handle: Forward,
}
#[derive(Default)]
pub struct Network {
    routes: Mutex<Vec<Route>>,
    host: Mutex<Option<Office>>,
    files: SyncMutex<HashMap<String, usize>>,
}
pub struct FileActivity<'a>(&'a Network, String);
impl Drop for FileActivity<'_> {
    fn drop(&mut self) {
        let mut counts = self.0.files.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = counts.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                counts.remove(&self.1);
            }
        }
    }
}
impl Network {
    pub fn enter_file(&self, id: &str) -> FileActivity<'_> {
        *self
            .files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_string())
            .or_default() += 1;
        FileActivity(self, id.to_owned())
    }
    pub async fn snapshot(&self, pool: &Sessions) -> Value {
        let state = pool.snapshot().await;
        let mut active = self.routes.lock().await;
        active.retain(|r| r.handle.running());
        let routes:Vec<_>=active.iter().map(|r|json!({"id":r.owner,"listen":r.handle.port,"destination":r.destination,"port":r.port})).collect();
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner()).clone();
        json!({"state":state,"routes":routes,"files":files})
    }

    pub async fn detach(&self, id: &str) {
        let mut active = self.routes.lock().await;
        while let Some(i) = active.iter().position(|r| r.owner == id) {
            active.swap_remove(i).handle.stop().await;
        }
    }
    pub async fn forward(&self, pool: &Sessions, data: &Value) -> Result<Value> {
        let id = data["id"]
            .as_str()
            .filter(|x| !x.is_empty())
            .context("请先选择 SSH 连接")?;
        let port = |key: &str| {
            data[key]
                .as_str()
                .unwrap_or("")
                .parse::<u16>()
                .context("端口无效")
        };
        let local = port("listen")?;
        let mut routes = self.routes.lock().await;
        routes.retain(|r| r.handle.running());
        match data["action"].as_str() {
            Some("start") => {
                let dst = data["destination"].as_str().context("缺少目标地址")?.trim();
                let remote = port("port")?;
                ensure!(
                    remote > 0 && !dst.is_empty() && routes.len() < 32,
                    "转发目标无效或已达上限"
                );
                let handle = pool
                    .run_saved(id, false, |m| async move {
                        m.forward(id, local, dst, remote).await
                    })
                    .await?;
                routes.push(Route {
                    owner: id.to_owned(),
                    destination: dst.to_owned(),
                    port: remote,
                    handle,
                });
            }
            Some("stop") => {
                let i = routes
                    .iter()
                    .position(|r| r.owner == id && r.handle.port == local)
                    .context("转发已停止")?;
                routes.swap_remove(i).handle.stop().await;
            }
            _ => bail!("invalid forwarding action"),
        }
        Ok(Value::Null)
    }

    pub async fn office(&self, data: &Value) -> Result<Value> {
        let mut slot = self.host.lock().await;
        if slot.as_mut().is_some_and(|h| !h.running()) {
            slot.take();
        }
        match data["action"].as_str() {
            Some("start") => {
                ensure!(slot.is_none(), "OpenSSH 已运行");
                ensure!(data["confirmed"] == true, "请先确认允许远程访问");
                let addr = data["address"]
                    .as_str()
                    .context("缺少地址")?
                    .trim()
                    .parse()
                    .context("请输入本机地址:端口")?;
                let key = data["publicKey"].as_str().context("缺少客户端公钥")?;
                *slot = Some(Office::start(addr, key).await?);
            }
            Some("stop") => {
                if let Some(h) = slot.take() {
                    h.stop().await?;
                }
            }
            Some("status") => {}
            _ => bail!("invalid listener action"),
        }
        Ok(match slot.as_ref() {
            Some(h) => {
                json!({"running":true,"user":h.user,"address":h.address,"fingerprint":h.fingerprint})
            }
            None => json!({"running":false}),
        })
    }
}
