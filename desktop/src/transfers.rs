//! Snapshot progress without passing file data through the UI bridge.
use anyhow::{Result, ensure};
use r_shell_core::{
    native_backend::{session::Sessions, transfer::Direction},
    ssh::transfer::Transfer,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Task {
    control: Transfer,
    bytes: Mutex<(u64, u64)>,
}
#[derive(Default)]
pub struct Transfers(Mutex<HashMap<String, Arc<Task>>>);
struct Lease<'a>(&'a Transfers, String);
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().remove(&self.1);
    }
}
impl Transfers {
    pub fn cancel(&self, id: &str) {
        if let Some(task) = self.0.lock().unwrap().get(id) {
            task.control.cancel.cancel();
        }
    }
    pub fn progress(&self, id: &str) -> Value {
        if let Some(task) = self.0.lock().unwrap().get(id) {
            let (done, total) = *task.bytes.lock().unwrap();
            return json!({"done":done,"total":total});
        }
        Value::Null
    }
    fn start(&self, id: &str, data: &Value) -> Result<(Arc<Task>, Lease<'_>)> {
        let task = Arc::new(Task {
            control: Transfer {
                resume: data["resume"] == true,
                ..Default::default()
            },
            ..Default::default()
        });
        {
            let mut tasks = self.0.lock().unwrap();
            ensure!(!tasks.contains_key(id), "此连接已有传输任务");
            tasks.insert(id.to_owned(), task.clone());
        }
        Ok((task, Lease(self, id.to_owned())))
    }

    pub async fn ftp(
        &self,
        client: &mut r_shell_core::ftp::Client,
        id: &str,
        direction: Direction,
        data: &Value,
    ) -> Result<Value> {
        let (task, _lease) = self.start(id, data)?;
        let local = data["local"].as_str().unwrap_or("");
        let remote = data["path"].as_str().unwrap_or("");
        ensure!(
            !local.is_empty() && !remote.is_empty(),
            "请指定本机和远端路径"
        );
        let result = client
            .transfer(direction, local, remote, &task.control, |n, total| {
                *task.bytes.lock().unwrap() = (n, total)
            })
            .await?;
        Ok(json!(result))
    }
    pub async fn run(
        &self,
        pool: &Sessions,
        id: &str,
        direction: Direction,
        data: &Value,
    ) -> Result<Value> {
        let field = |k: &str| data[k].as_str().unwrap_or("");
        let (local, path) = (field("local"), field("path"));
        let (task, _lease) = self.start(id, data)?;
        let result = pool
            .run_saved(id, false, |manager| {
                let task = task.clone();
                async move {
                    manager
                        .transfer(id, direction, local, path, &task.control, |n, total| {
                            *task.bytes.lock().unwrap() = (n, total);
                        })
                        .await
                }
            })
            .await?;
        Ok(json!(result))
    }
}

pub(crate) enum Destination<'a> {
    Session(&'a r_shell_core::native_backend::NativeConnectionManager),
    Ftp(&'a mut r_shell_core::ftp::Client),
}
impl Transfers {
    pub async fn import(
        &self,
        id: &str,
        plan: &crate::imports::Plan,
        mut destination: Destination<'_>,
    ) -> Result<Value> {
        use anyhow::Context;
        let (task, _lease) = self.start(id, &Value::Null)?;
        *task.bytes.lock().unwrap() = (0, plan.bytes);
        let (root, existing) = match &mut destination {
            Destination::Session(m) => (
                m.sftp_realpath(id, &plan.base).await?,
                m.sftp_list(id, &plan.base).await?,
            ),
            Destination::Ftp(c) => c.list(&plan.base).await?,
        };
        plan.check_destination(&root, &existing)?;
        let mut completed = 0;
        for item in &plan.entries {
            ensure!(
                !task.control.cancel.is_cancelled(),
                "已取消导入，已上传的项目会保留"
            );
            item.unchanged()?;
            let path = format!("{}/{}", root.trim_end_matches('/'), item.relative);
            let result = async {
                if item.folder {
                    match &mut destination {
                        Destination::Session(m) => m.create_folder(id, &path).await?,
                        Destination::Ftp(c) => c.create_folder(&path).await?,
                    }
                } else {
                    let local = item.path.to_str().context("无效本机路径")?;
                    let report =
                        |n: u64, _| *task.bytes.lock().unwrap() = (completed + n, plan.bytes);
                    let count = match &mut destination {
                        Destination::Session(m) => {
                            m.transfer(id, Direction::Upload, local, &path, &task.control, report)
                                .await?
                        }
                        Destination::Ftp(c) => {
                            c.transfer(Direction::Upload, local, &path, &task.control, report)
                                .await?
                        }
                    };
                    ensure!(count == item.size, "传输大小不一致");
                    completed += count;
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            result.with_context(|| format!("导入中断：{}。已完成的项目会保留", item.relative))?;
        }
        Ok(json!({"files":plan.files,"folders":plan.entries.len()-plan.files,"bytes":completed}))
    }
}
