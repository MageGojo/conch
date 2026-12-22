//! Keep connection secrets out of SQLite, exports and the UI. Production never uses a mock.
use super::SavedConnection;
use anyhow::{Result, bail, ensure};
use zeroize::Zeroizing;

pub(crate) trait Vault: Send + Sync {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>>;
    fn put(&self, id: &str, bytes: &[u8]) -> Result<()>;
    fn erase(&self, id: &str) -> Result<()>;
}

pub(crate) struct System(pub(crate) &'static str);

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn entry(service: &str, id: &str) -> Result<keyring::Entry> {
    ensure!(uuid::Uuid::parse_str(id).is_ok(), "invalid vault reference");
    keyring::Entry::new(service, id).map_err(|_| anyhow::anyhow!("cannot open OS credential store"))
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl Vault for System {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
        entry(self.0, id)?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(|_| anyhow::anyhow!("凭据不可用，请解锁系统凭据库或重新设置此连接的凭据"))
    }
    fn put(&self, id: &str, bytes: &[u8]) -> Result<()> {
        entry(self.0, id)?.set_secret(bytes).map_err(|_| {
            anyhow::anyhow!("无法写入系统凭据库，未保存明文。请解锁凭据库或仅本次使用。")
        })
    }
    fn erase(&self, id: &str) -> Result<()> {
        match entry(self.0, id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => bail!("could not retire previous credential"),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl Vault for System {
    fn get(&self, _: &str) -> Result<Zeroizing<Vec<u8>>> {
        bail!("unsupported OS credential store")
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<()> {
        bail!("unsupported OS credential store")
    }
    fn erase(&self, _: &str) -> Result<()> {
        bail!("unsupported OS credential store")
    }
}

/// Write new immutable slots first, publish references atomically, retire old slots last.
pub(crate) struct Staging<'a> {
    vault: &'a dyn Vault,
    fresh: Vec<String>,
    retire: Vec<String>,
}
impl<'a> Staging<'a> {
    pub fn new(vault: &'a dyn Vault) -> Self {
        Self {
            vault,
            fresh: vec![],
            retire: vec![],
        }
    }
    pub fn store(&mut self, bytes: &[u8]) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.vault.put(&id, bytes)?;
        self.fresh.push(id.clone());
        ensure!(
            self.vault.get(&id)?.as_slice() == bytes,
            "credential verification failed"
        );
        Ok(id)
    }
    pub fn hydrate(&self, c: &mut SavedConnection) -> Result<()> {
        if let Some(id) = &c.vault_ref {
            let data = self.vault.get(id)?;
            let (owner, password, passphrase): (String, Option<String>, Option<String>) =
                serde_json::from_slice(&data)
                    .map_err(|_| anyhow::anyhow!("invalid credential entry"))?;
            ensure!(
                owner == c.id,
                "credential does not belong to this connection"
            );
            c.password = password;
            c.passphrase = passphrase;
        }
        Ok(())
    }
    pub fn replace(&mut self, c: &mut SavedConnection) -> Result<()> {
        self.retire.extend(c.vault_ref.take());
        c.stored_password = c.password.as_ref().is_some_and(|p| !p.is_empty());
        if c.password.is_some() || c.passphrase.is_some() {
            let bytes = Zeroizing::new(serde_json::to_vec(&(&c.id, &c.password, &c.passphrase))?);
            c.vault_ref = Some(self.store(&bytes)?);
        }
        c.password = None;
        c.passphrase = None;
        Ok(())
    }
    pub fn remove(&mut self, c: &SavedConnection) {
        self.retire.extend(c.vault_ref.clone());
    }
    pub fn committed(mut self) {
        self.fresh.clear();
        for id in self.retire.drain(..) {
            if self.vault.erase(&id).is_err() {
                eprintln!("warning: old credential cleanup pending");
            }
        }
    }
}
impl Drop for Staging<'_> {
    fn drop(&mut self) {
        for id in self.fresh.drain(..) {
            let _ = self.vault.erase(&id);
        }
    }
}
