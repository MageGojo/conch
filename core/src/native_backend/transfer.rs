//! A cancellable transfer is never submitted to the reconnect replay loop.
use super::{Backend, NativeConnectionManager};
use crate::ssh::transfer::Transfer;
use anyhow::{Result, bail, ensure};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

impl NativeConnectionManager {
    /// Create exactly one new directory. An existing object is a conflict.
    pub async fn create_folder(&self, id: &str, path: &str) -> Result<()> {
        ensure!(
            path.starts_with('/') && !path.contains(['\0', '\r', '\n']),
            "invalid directory"
        );
        let client = self.client(id).await?;
        let guard = client.read().await;
        match &*guard {
            Backend::Ssh(c) => c.create_folder(path).await,
            Backend::Adb(c) => c
                .execute_command(&format!(
                    "mkdir -- {}",
                    crate::ios_ssh::shell_single_quote(path)
                ))
                .await
                .map(|_| ()),
        }
    }

    pub async fn transfer(
        &self,
        id: &str,
        direction: Direction,
        local: &str,
        remote: &str,
        control: &Transfer,
        progress: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        ensure!(!local.is_empty() && !remote.is_empty(), "missing path");
        let client = self.client(id).await?;
        let guard = client.read().await;
        match &*guard {
            Backend::Ssh(c) => match direction {
                Direction::Upload => c.upload(local, remote, control, progress).await,
                Direction::Download => c.download(remote, local, control, progress).await,
            },
            Backend::Adb(c) => {
                ensure!(
                    !control.resume,
                    "ADB push/pull does not support resuming; use SSH or disable resume"
                );
                tokio::select! {
                    biased;
                    _=control.cancel.cancelled()=>bail!("transfer cancelled"),
                    r=async{match direction{
                        Direction::Upload=>c.push(local,remote,progress).await,
                        Direction::Download=>c.pull(remote,local,progress).await,
                    }}=>r
                }
            }
        }
    }
}
