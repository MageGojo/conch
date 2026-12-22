//! One connection attempt per id. A lease pins a specific transport, not a
//! mutable map entry: a late failure cannot evict a replacement connection.
use super::{Backend, NativeConnectionManager as Manager, SshConfig};
use crate::{connections, ios_ssh::ExecProfile};
use anyhow::{Result, bail};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[derive(Clone)]
pub enum Target {
    Ssh(SshConfig, ExecProfile),
    Adb(String),
}

impl Target {
    pub fn saved(id: &str) -> Result<Self> {
        let c = connections::find(id)?;
        if c.protocol.eq_ignore_ascii_case("adb") {
            return Ok(Self::Adb(format!("{}:{}", c.host, c.port)));
        }
        Ok(Self::Ssh(
            connections::build_ssh_config(&c, false)?,
            ExecProfile::from_connection(&c),
        ))
    }

    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Adb(a), Self::Adb(b)) => a == b,
            (Self::Ssh(a, p), Self::Ssh(b, q)) => {
                a == b
                    && p.ios == q.ios
                    && p.elevate == q.elevate
                    && p.elevate_password == q.elevate_password
            }
            _ => false,
        }
    }

    async fn connect(&self, id: &str) -> Result<Arc<Manager>> {
        let manager = Arc::new(Manager::new());
        match self {
            Self::Ssh(config, profile) => {
                manager
                    .create_connection_with_profile(
                        id.to_owned(),
                        config.clone(),
                        Some(profile.clone()),
                    )
                    .await?
            }
            Self::Adb(serial) => {
                manager
                    .create_adb_connection(id.to_owned(), serial.clone())
                    .await?
            }
        }
        Ok(manager)
    }
}

#[derive(Default)]
struct Slot {
    target: Option<Target>,
    live: Option<Arc<Manager>>,
    failures: u32,
    last_used: Option<tokio::time::Instant>,
    retry_at: Option<tokio::time::Instant>,
}

#[derive(Default)]
pub struct Sessions {
    slots: Mutex<HashMap<String, Arc<Mutex<Slot>>>>,
}

fn transient(error: &str) -> bool {
    let s = error.to_ascii_lowercase();
    [
        "channel send error",
        "connection reset",
        "connection timed out",
        "broken pipe",
        "keepalive timeout",
        "not connected",
        "early eof",
        "unexpected eof",
        "device offline",
        "device not found",
        "connection aborted",
        "channel closed",
        "transport endpoint",
        "connection closed",
        "network is unreachable",
        "inactivity timeout",
    ]
    .iter()
    .any(|needle| s.contains(needle))
}

fn delay(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.saturating_sub(1).min(4))
}

async fn ready(manager: &Manager, id: &str) -> bool {
    let Ok(client) = manager.client(id).await else {
        return false;
    };
    let guard = client.read().await;
    match &*guard {
        Backend::Ssh(c) => c.is_connected(),
        Backend::Adb(c) => c.ready().await,
    }
}

impl Sessions {
    /// Non-blocking snapshot. Looking at the graph must not open any connection or reset idle timers.
    pub async fn snapshot(&self) -> std::collections::BTreeMap<String, &'static str> {
        let entries = self.slots.lock().await.clone();
        let mut result = std::collections::BTreeMap::new();
        for (id, slot) in entries {
            let status = match slot.try_lock() {
                Err(_) => "connecting",
                Ok(s) => match s.live.as_ref() {
                    None => "failed",
                    Some(m) => {
                        let alive = match m.client(&id).await {
                            Err(_) => false,
                            Ok(client) => match client.try_read() {
                                Ok(guard) => match &*guard {
                                    Backend::Ssh(c) => c.is_connected(),
                                    Backend::Adb(c) => c.is_connected(),
                                },
                                Err(_) => true,
                            },
                        };
                        if !alive {
                            "failed"
                        } else if s
                            .last_used
                            .is_some_and(|last| last.elapsed() >= Duration::from_secs(60))
                        {
                            "idle"
                        } else {
                            "active"
                        }
                    }
                },
            };
            result.insert(id, status);
        }
        result
    }

    pub async fn ids(&self) -> Vec<String> {
        let entries = self.slots.lock().await.clone();
        let mut ids = Vec::new();
        for (id, slot) in entries {
            if let Ok(s) = slot.try_lock()
                && s.live.is_some()
            {
                ids.push(id);
            }
        }
        ids.sort();
        ids
    }

    pub async fn close(&self, id: &str) -> bool {
        let slot = self.slots.lock().await.remove(id);
        let Some(slot) = slot else { return false };
        let mut state = slot.lock().await;
        let existed = state.target.take().is_some();
        let old = state.live.take();
        drop(state);
        if let Some(old) = old {
            let _ = old.close_connection(id).await;
        }
        existed
    }

    pub async fn open(&self, id: &str, target: Target, force: bool) -> Result<bool> {
        self.acquire(id, Some(target), force)
            .await
            .map(|(_, reused)| reused)
    }

    async fn acquire(
        &self,
        id: &str,
        target: Option<Target>,
        force: bool,
    ) -> Result<(Arc<Manager>, bool)> {
        let slot = {
            let mut slots = self.slots.lock().await;
            if target.is_some() {
                slots.entry(id.to_owned()).or_default().clone()
            } else if let Some(s) = slots.get(id) {
                s.clone()
            } else {
                bail!("no open session '{id}'. Open one first with ssh_session_open.")
            }
        };
        let mut s = slot.lock().await;
        let same = match (&s.target, &target) {
            (Some(old), Some(new)) => old.matches(new),
            _ => true,
        };
        if !force && same {
            if let Some(live) = s.live.clone() {
                if ready(&live, id).await {
                    s.last_used = Some(tokio::time::Instant::now());
                    return Ok((live, true));
                }
                s.live = None;
            }
            if s.retry_at.is_some_and(|t| t > tokio::time::Instant::now()) {
                bail!("连接恢复中，请稍后重试");
            }
        }
        let Some(next) = target.or_else(|| s.target.clone()) else {
            bail!("session closed")
        };
        // A foreground host-key review may take up to 90 s, outside each dial timeout.
        let limit = if crate::ssh::host_key::interactive() {
            145
        } else {
            32
        };
        let result = tokio::time::timeout(Duration::from_secs(limit), next.connect(id))
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("connection timed out")));
        match result {
            Ok(live) => {
                *s = Slot {
                    target: Some(next),
                    live: Some(live.clone()),
                    last_used: Some(tokio::time::Instant::now()),
                    ..Slot::default()
                };
                Ok((live, false))
            }
            Err(e) => {
                s.failures = s.failures.saturating_add(1);
                s.retry_at = Some(tokio::time::Instant::now() + delay(s.failures));
                Err(e)
            }
        }
    }

    /// Only an explicitly read-only operation can be replayed after a drop.
    pub async fn run<T, F, Fut>(&self, id: &str, read_only: bool, op: F) -> Result<T>
    where
        F: Fn(Arc<Manager>) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        self.execute(id, None, read_only, op).await
    }

    pub async fn run_saved<T, F, Fut>(&self, id: &str, read_only: bool, op: F) -> Result<T>
    where
        F: Fn(Arc<Manager>) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        self.execute(id, Some(Target::saved(id)?), read_only, op)
            .await
    }

    async fn execute<T, F, Fut>(
        &self,
        id: &str,
        mut target: Option<Target>,
        read_only: bool,
        op: F,
    ) -> Result<T>
    where
        F: Fn(Arc<Manager>) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        for attempt in 0..=1 {
            let (live, _) = self.acquire(id, target.take(), false).await?;
            let result = op(live.clone()).await;
            if let Err(e) = &result
                && transient(&format!("{e:#}"))
            {
                let slot = self.slots.lock().await.get(id).cloned();
                if let Some(slot) = slot {
                    let mut s = slot.lock().await;
                    if s.live.as_ref().is_some_and(|m| Arc::ptr_eq(m, &live)) {
                        s.live = None;
                        if read_only && attempt == 0 {
                            continue;
                        }
                    }
                }
            }
            return result;
        }
        unreachable!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_only_transport_failures_and_bound_backoff() {
        for e in [
            "Channel send error",
            "Connection reset by peer",
            "device offline",
        ] {
            assert!(transient(e));
        }
        for e in [
            "Permission denied",
            "authentication failed",
            "device unauthorized",
            "Command failed with code: Some(1)",
        ] {
            assert!(!transient(e));
        }
        assert_eq!(
            [1, 2, 3, 4, 5, 99].map(|n| delay(n).as_secs()),
            [1, 2, 4, 8, 16, 16]
        );
    }

    #[tokio::test]
    async fn closed_session_never_redials() {
        let sessions = Sessions::default();
        assert!(!sessions.close("closed").await);
        assert!(
            sessions
                .run("closed", true, |_| async { Ok(()) })
                .await
                .is_err()
        );
        assert!(sessions.slots.lock().await.is_empty());
    }
}
