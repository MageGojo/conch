//! File-only sessions. FTP never falls through to SSH command, monitor, PTY or forwarding.
use crate::transfers::Transfers;
use anyhow::{Context, Result, bail};
use r_shell_core::{
    connections, ftp::Client, model::SavedConnection, native_backend::transfer::Direction,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Default)]
struct Slot {
    client: Option<Client>,
    endpoint: Option<(String, String, u16, String)>,
    used: Option<Instant>,
}
#[derive(Default)]
pub struct Pool(Mutex<HashMap<String, Arc<Mutex<Slot>>>>);

impl Pool {
    pub async fn close(&self, id: &str) {
        let old = self.0.lock().await.remove(id);
        if let Some(slot) = old
            && let Some(mut c) = slot.lock().await.client.take()
        {
            c.quit().await;
        }
    }
    pub async fn states(&self) -> BTreeMap<String, &'static str> {
        let all = self.0.lock().await.clone();
        let mut states = BTreeMap::new();
        for (id, slot) in all {
            let state = match slot.try_lock() {
                Err(_) => "connecting",
                Ok(entry) if entry.client.is_none() => "failed",
                Ok(entry) if entry.used.is_some_and(|t| t.elapsed().as_secs() >= 60) => "idle",
                Ok(_) => "active",
            };
            states.insert(id, state);
        }
        states
    }
    pub async fn dispatch(
        &self,
        record: &SavedConnection,
        op: &str,
        data: &Value,
        transfers: &Transfers,
        import: Option<&crate::imports::Plan>,
    ) -> Result<Value> {
        let id = &record.id;
        let key = (
            record.protocol.clone(),
            record.host.clone(),
            record.port,
            record.username.clone(),
        );
        let slot = self.0.lock().await.entry(id.clone()).or_default().clone();
        let mut state = slot.lock().await;
        let cached = state.endpoint.as_ref() == Some(&key) && op != "reconnect";
        let mut session = match state.client.take() {
            Some(mut c) if cached => {
                if c.alive().await {
                    Some(c)
                } else {
                    None
                }
            }
            _ => None,
        };
        if session.is_none() {
            let c = connections::find(id)?;
            anyhow::ensure!(
                c.host == record.host
                    && c.username == record.username
                    && c.port == record.port
                    && c.protocol == record.protocol,
                "连接资料已变更，请刷新"
            );
            session = Some(Client::connect(&c).await?);
        }
        let mut client = session.context("FTP session closed")?;
        let task = async {
            let path = data["path"].as_str().unwrap_or(".");
            Ok::<Value, anyhow::Error>(match op {
                "connect" | "reconnect" => Value::Null,
                "list" => {
                    let (root, files) = client.list(path).await?;
                    json!({"root":root,"files":files.iter().map(|f|json!({"name":f.name,"dir":f.is_dir,"size":f.size,"link":f.is_symlink,"modified":f.modified_unix,"mode":f.permissions,"owner":f.owner})).collect::<Vec<_>>()})
                }
                "read" => json!(String::from_utf8(client.read(path).await?)?),
                "write" => json!(
                    client
                        .write(
                            path,
                            data["content"].as_str().context("未提供内容")?.as_bytes()
                        )
                        .await?
                ),
                "rename" => {
                    client
                        .rename(path, data["to"].as_str().context("缺少目标路径")?)
                        .await?;
                    Value::Null
                }
                "delete" => {
                    client.delete(path, data["directory"] == true).await?;
                    Value::Null
                }
                "importRun" => {
                    transfers
                        .import(
                            id,
                            import.context("缺少导入计划")?,
                            crate::transfers::Destination::Ftp(&mut client),
                        )
                        .await?
                }
                "upload" | "download" => {
                    let direction = if op == "upload" {
                        Direction::Upload
                    } else {
                        Direction::Download
                    };
                    transfers.ftp(&mut client, id, direction, data).await?
                }
                _ => bail!("FTP 仅支持文件管理"),
            })
        };
        let result = if matches!(op, "upload" | "download" | "importRun") {
            task.await
        } else {
            tokio::time::timeout(Duration::from_secs(45), task)
                .await
                .context("FTP 操作超时")?
        };
        if result.is_ok() {
            state.client = Some(client);
            state.endpoint = Some(key);
            state.used = Some(Instant::now());
        }
        result
    }
}
