//! Only a random slot reference and the launch preference live on disk.
//! The scoped grant and bearer token stay together in the OS credential store.
use super::{Activity, Grant, McpBridge, McpMode, access::Access, new_token};
use crate::storage::{
    self,
    vault::{Staging, System, Vault},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
    sync::Arc,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    Mcp,
    Acp,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    slot: String,
    resume: bool,
}

#[derive(Serialize, Deserialize)]
struct Record {
    protocol: Protocol,
    mode: McpMode,
    grant: Grant,
    binding: [u8; 32],
    token: String,
}

// A second window can revoke a grant while its first listener is still up.
// Check the random generation, not the launch preference or a cached token.
pub(super) struct Registration {
    path: PathBuf,
    slot: String,
}
impl Registration {
    pub(super) fn current(&self) -> bool {
        !self.path.is_symlink()
            && fs::read(&self.path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Marker>(&b).ok())
                .is_some_and(|m| m.slot == self.slot)
    }
}

pub struct DesktopGrants {
    path: PathBuf,
    protocol: Protocol,
    vault: Arc<dyn Vault>,
}

impl DesktopGrants {
    pub fn system(protocol: Protocol) -> Result<Self> {
        let (file, service) = match protocol {
            Protocol::Mcp => ("desktop-mcp-grant.json", "org.conch.desktop.mcp.v1"),
            Protocol::Acp => ("desktop-acp-grant.json", "org.conch.desktop.acp.v1"),
        };
        Ok(Self {
            path: storage::workspace_path()?.with_file_name(file),
            protocol,
            vault: Arc::new(System(service)),
        })
    }

    fn marker(&self) -> Result<Option<Marker>> {
        ensure!(!self.path.is_symlink(), "授权文件不能是符号链接");
        let data = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let marker: Marker =
            serde_json::from_slice(&data).context("授权索引损坏，请撤销后重新授权")?;
        ensure!(
            uuid::Uuid::parse_str(&marker.slot).is_ok(),
            "授权索引无效，请撤销后重新授权"
        );
        Ok(Some(marker))
    }

    /// None means a first launch, not an invitation to mint a fresh credential.
    pub fn auto_start(&self) -> Result<Option<bool>> {
        Ok(self.marker()?.map(|m| m.resume))
    }

    fn publish(&self, marker: &Marker, create: bool) -> Result<()> {
        let dir = self.path.parent().context("missing grant directory")?;
        storage::private_dir(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&serde_json::to_vec(marker)?)?;
        f.as_file().sync_all()?;
        if create {
            f.persist_noclobber(&self.path)?;
        } else {
            f.persist(&self.path)?;
        }
        Ok(())
    }

    pub fn set_auto_start(&self, enabled: bool) -> Result<()> {
        let mut marker = self.marker()?.context("没有可恢复的长期授权")?;
        if marker.resume != enabled {
            marker.resume = enabled;
            self.publish(&marker, false)?;
        }
        Ok(())
    }

    pub fn create(
        &self,
        mode: McpMode,
        grant: Grant,
        activity: Activity,
    ) -> Result<Arc<McpBridge>> {
        ensure!(self.marker()?.is_none(), "已有长期授权，请先撤销");
        ensure!(
            self.protocol != Protocol::Acp || !grant.manage,
            "ACP 不允许管理连接"
        );
        let mut record = Record {
            protocol: self.protocol,
            mode,
            grant,
            token: new_token(),
            binding: [0; 32],
        };
        let mut access =
            Access::persistent(record.grant.clone(), Zeroizing::new(record.token.clone()))?;
        record.grant = access.grant.clone();
        record.binding = access.binding()?;
        let bytes = Zeroizing::new(serde_json::to_vec(&record)?);
        zeroize::Zeroize::zeroize(&mut record.token);
        let mut slots = Staging::new(self.vault.as_ref());
        let slot = slots
            .store(&bytes)
            .context("无法保存长期授权，请解锁系统凭据库，或使用临时授权")?;
        self.publish(
            &Marker {
                slot: slot.clone(),
                resume: true,
            },
            true,
        )?;
        slots.committed();
        access.registration = Some(Registration {
            path: self.path.clone(),
            slot,
        });
        Ok(Arc::new(McpBridge {
            mode,
            access,
            activity: Some(activity),
            sessions: Default::default(),
        }))
    }

    pub fn restore(&self, activity: Activity) -> Result<(McpMode, Arc<McpBridge>)> {
        let marker = self.marker()?.context("未找到长期授权")?;
        let data = self
            .vault
            .get(&marker.slot)
            .context("无法读取长期授权，请解锁系统凭据库后重试")?;
        let record: Record =
            serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!("长期授权记录无效"))?;
        let token = Zeroizing::new(record.token);
        ensure!(record.protocol == self.protocol, "授权协议不匹配");
        ensure!(
            self.protocol != Protocol::Acp || !record.grant.manage,
            "ACP 不允许管理连接"
        );
        // Compare to the original targets and jump chain, never silently
        // re-authorize a new host just because its ID or name was reused.
        let mut access = Access::persistent(record.grant, token)
            .context("连接已更改或不可用，请检查后重新授权")?;
        ensure!(
            access.binding()? == record.binding,
            "连接、凭据或跳板已更改，请撤销后重新授权"
        );
        ensure!(
            self.marker()?.is_some_and(|m| m.slot == marker.slot),
            "授权已撤销"
        );
        access.registration = Some(Registration {
            path: self.path.clone(),
            slot: marker.slot,
        });
        Ok((
            record.mode,
            Arc::new(McpBridge {
                mode: record.mode,
                access,
                activity: Some(activity),
                sessions: Default::default(),
            }),
        ))
    }

    /// Caller invalidates the live bridge first. Remove the resume path even
    /// when the vault is locked. Never treat a read error as a new grant.
    pub fn forget(&self) -> Result<()> {
        let marker = self.marker();
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).context("未能删除授权索引，服务已停止，请重试撤销"),
        }
        if let Ok(Some(m)) = marker
            && self.vault.erase(&m.slot).is_err()
        {
            bail!("已取消授权并删除索引，但凭据库清理失败");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, sync::Mutex};
    use tokio::time::{Duration, timeout};
    #[derive(Default)]
    struct TestVault(Mutex<HashMap<String, Vec<u8>>>);
    impl Vault for TestVault {
        fn put(&self, id: &str, v: &[u8]) -> Result<()> {
            self.0.lock().unwrap().insert(id.into(), v.to_vec());
            Ok(())
        }
        fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
            Ok(Zeroizing::new(
                self.0.lock().unwrap().get(id).context("locked")?.clone(),
            ))
        }
        fn erase(&self, id: &str) -> Result<()> {
            self.0.lock().unwrap().remove(id);
            Ok(())
        }
    }
    fn persistent() -> Grant {
        Grant {
            minutes: 0,
            client: "test-agent".into(),
            root: Some("/srv/demo".into()),
            write: true,
            ..Default::default()
        }
    }
    #[tokio::test]
    async fn restart_reuses_only_the_original_scope_and_revocation_rotates_both_protocols()
    -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Arc::new(TestVault::default());
        let store = |protocol| DesktopGrants {
            protocol,
            vault: vault.clone(),
            path: directory.path().join(if protocol == Protocol::Mcp {
                "m.json"
            } else {
                "a.json"
            }),
        };
        let mut tokens = Vec::new();
        for protocol in [Protocol::Mcp, Protocol::Acp] {
            let s = store(protocol);
            assert_eq!(s.auto_start()?, None);
            let first = s.create(McpMode::Stateless, persistent(), Activity::default())?;
            assert_eq!(s.auto_start()?, Some(true));
            assert!(
                timeout(Duration::from_millis(10), first.access.expired())
                    .await
                    .is_err()
            );
            let auth = Zeroizing::new(format!("Bearer {}", first.desktop_token().unwrap()));
            let index = fs::read_to_string(&s.path)?;
            assert!(
                !index.contains("test-agent")
                    && !index.contains("/srv/demo")
                    && !index.contains(first.desktop_token().unwrap())
            );
            assert!(
                s.create(McpMode::Compatible, persistent(), Activity::default())
                    .is_err()
            );
            first.revoke();
            assert!(!first.access.authentic(&auth));
            drop(first);
            let restarted = store(protocol);
            let (mode, live) = restarted.restore(Activity::default())?;
            assert_eq!(mode, McpMode::Stateless);
            assert!(live.access.authentic(&auth));
            assert!(live.access.tool("ssh_write_file") && !live.access.tool("ssh_exec"));
            assert_eq!(live.grant().root.as_deref(), Some("/srv/demo"));
            assert!(live.approval_queue().is_empty());
            restarted.set_auto_start(false)?;
            assert_eq!(store(protocol).auto_start()?, Some(false));
            assert!(live.access.authentic(&auth));
            restarted.set_auto_start(true)?;
            tokens.push(auth);
        }
        for (i, protocol) in [Protocol::Mcp, Protocol::Acp].into_iter().enumerate() {
            let s = store(protocol);
            let (_, live) = s.restore(Activity::default())?;
            assert!(live.access.authentic(&tokens[i]));
            assert!(!live.access.authentic(&tokens[1 - i]));
            let waiter = live.clone();
            let pending = tokio::spawn(async move {
                waiter
                    .access
                    .confirm("ssh_write_file", serde_json::json!({}))
                    .await
            });
            tokio::task::yield_now().await;
            assert_eq!(live.approval_queue().len(), 1);
            live.revoke();
            assert!(pending.await?.is_err());
            assert!(live.approval_queue().is_empty());
            let (_, other) = s.restore(Activity::default())?;
            s.forget()?;
            assert!(!other.access.authentic(&tokens[i]));
            assert!(s.restore(Activity::default()).is_err());
            let fresh = s.create(McpMode::Compatible, persistent(), Activity::default())?;
            assert!(!fresh.access.authentic(&tokens[i]));
            s.forget()?;
        }
        assert!(vault.0.lock().unwrap().is_empty());
        Ok(())
    }

    #[test]
    fn missing_vault_wrong_protocol_changed_binding_and_temporary_limits_fail_closed() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let vault = Arc::new(TestVault::default());
        let mut s = DesktopGrants {
            protocol: Protocol::Mcp,
            path: dir.path().join("m.json"),
            vault: vault.clone(),
        };
        assert!(
            McpBridge::for_client(Default::default(), persistent(), new_token(), false).is_err()
        );
        assert!(
            s.create(
                Default::default(),
                Grant {
                    adhoc: true,
                    ..persistent()
                },
                Default::default()
            )
            .is_err()
        );
        let _live = s.create(Default::default(), persistent(), Default::default())?;
        s.protocol = Protocol::Acp;
        assert!(s.restore(Default::default()).is_err());
        s.protocol = Protocol::Mcp;
        let slot = s.marker()?.unwrap().slot;
        let mut altered: Record = serde_json::from_slice(&vault.get(&slot)?)?;
        altered.binding[0] ^= 1;
        vault.put(&slot, &serde_json::to_vec(&altered)?)?;
        assert!(s.restore(Default::default()).is_err());
        vault.erase(&slot)?;
        assert!(s.restore(Default::default()).is_err());
        assert!(
            s.create(Default::default(), persistent(), Default::default())
                .is_err()
        );
        s.forget()?;
        assert_eq!(s.auto_start()?, None);
        Ok(())
    }
}
