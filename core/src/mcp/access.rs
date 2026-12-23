//! One immutable client grant per listener or stdio process. Only an explicit desktop grant may be persistent.
//! No command strings, paths, hostnames or credentials are written to the audit log.
use super::McpBridge;
use crate::{
    connections,
    model::{PersistedWorkspace, SavedConnection},
    storage,
};
use anyhow::{Context, Result, bail, ensure};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grant {
    pub client: String,
    pub targets: Vec<String>,
    pub root: Option<String>,
    pub exec: bool,
    pub write: bool,
    pub manage: bool,
    pub adhoc: bool,
    pub minutes: u64,
}
impl Default for Grant {
    fn default() -> Self {
        Self {
            client: "local".into(),
            targets: vec![],
            root: None,
            exec: false,
            write: false,
            manage: false,
            adhoc: false,
            minutes: 30,
        }
    }
}

struct Pending {
    info: Value,
    until: Instant,
    answer: oneshot::Sender<bool>,
}

pub(super) struct Access {
    pub grant: Grant,
    // Set by the authenticated HTTP constructor, never by client JSON.
    pub(super) token_only: bool,
    pins: BTreeMap<String, [u8; 32]>,
    until: Option<Instant>,
    pub(super) registration: Option<super::remember::Registration>,
    pub revoked: tokio_util::sync::CancellationToken,
    token: Zeroizing<String>,
    graphical: bool,
    pending: Mutex<BTreeMap<String, Pending>>,
    adhoc: Mutex<std::collections::HashSet<String>>,
    prompt: tokio::sync::Mutex<()>,
}

fn fingerprint(w: &PersistedWorkspace, c: &SavedConnection) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut current = c;
    for _ in 0..=4 {
        hash.update(serde_json::to_vec(current)?);
        hash.update(
            Zeroizing::new(serde_json::to_vec(&(
                &current.vault_ref,
                &current.password,
                &current.passphrase,
            ))?)
            .as_slice(),
        );
        match current.tags.iter().find_map(|s| s.strip_prefix("jump:")) {
            None => return Ok(hash.finalize().into()),
            Some(reference) => {
                current = connections::select(&w.connections, reference.trim(), true)?
            }
        }
    }
    bail!("invalid jump chain")
}

fn plain_absolute(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains(['\\', '\0', '\r', '\n'])
        && !path.split('/').any(|p| p == "." || p == "..")
}
pub(super) fn inside(root: &str, path: &str) -> bool {
    plain_absolute(root) && plain_absolute(path) && std::path::Path::new(path).starts_with(root)
}

pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Access {
    pub(super) fn authenticated(
        client: String,
        minutes: u64,
        token: Zeroizing<String>,
        graphical: bool,
    ) -> Result<Self> {
        let grant = Grant {
            client,
            minutes,
            root: Some("/".into()),
            exec: true,
            write: true,
            manage: true,
            adhoc: true,
            ..Default::default()
        };
        let until = if minutes == 0 && graphical {
            None
        } else {
            Some(Self::deadline(minutes)?)
        };
        let mut access = Self::checked(grant, token, graphical, until)?;
        access.token_only = true;
        Ok(access)
    }

    fn deadline(minutes: u64) -> Result<Instant> {
        ensure!(
            (1..=1440).contains(&minutes),
            "grant duration must be 1–1440 minutes"
        );
        Ok(Instant::now() + Duration::from_secs(minutes * 60))
    }
    pub fn build(grant: Grant, token: String, graphical: bool) -> Result<Self> {
        let until = Self::deadline(grant.minutes)?;
        Self::checked(grant, Zeroizing::new(token), graphical, Some(until))
    }
    pub(super) fn persistent(grant: Grant, token: Zeroizing<String>) -> Result<Self> {
        ensure!(
            grant.minutes == 0 && !grant.adhoc,
            "invalid persistent grant"
        );
        Self::checked(grant, token, true, None)
    }
    fn checked(
        mut grant: Grant,
        token: Zeroizing<String>,
        graphical: bool,
        until: Option<Instant>,
    ) -> Result<Self> {
        ensure!(
            token.len() >= 32 && token.len() <= 256 && token.bytes().all(|c| c.is_ascii_graphic()),
            "MCP token must contain 32–256 non-space ASCII bytes"
        );

        ensure!(
            !grant.client.is_empty()
                && grant.client.len() <= 64
                && grant
                    .client
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_.-".contains(c)),
            "invalid client label"
        );
        if let Some(root) = &grant.root {
            ensure!(
                plain_absolute(root),
                "choose an absolute remote directory without .."
            );
        }
        ensure!(
            !grant.write || grant.root.is_some(),
            "file writes require a remote root"
        );
        let mut pins = BTreeMap::new();
        if !grant.targets.is_empty() {
            let w = storage::load_workspace()?;
            for reference in &grant.targets {
                let c = connections::select(&w.connections, reference, true)?;
                pins.insert(c.id.clone(), fingerprint(&w, c)?);
            }
        }
        grant.targets = pins.keys().cloned().collect();
        Ok(Self {
            until,
            grant,
            pins,
            token_only: false,
            token,
            revoked: Default::default(),
            registration: None,
            graphical,
            pending: Default::default(),
            adhoc: Default::default(),
            prompt: Default::default(),
        })
    }
    pub(super) fn binding(&self) -> Result<[u8; 32]> {
        Ok(Sha256::digest(serde_json::to_vec(&self.pins)?).into())
    }
    pub async fn expired(&self) {
        match self.until {
            Some(end) => tokio::time::sleep_until(end.into()).await,
            None => std::future::pending().await,
        }
    }
    pub fn valid(&self) -> bool {
        if self.revoked.is_cancelled() || self.until.is_some_and(|end| Instant::now() >= end) {
            return false;
        }
        if self
            .registration
            .as_ref()
            .is_some_and(|entry| !entry.current())
        {
            self.revoked.cancel();
            return false;
        }
        true
    }
    fn matches_token(&self, candidate: &str) -> bool {
        use subtle::ConstantTimeEq;
        self.valid() && bool::from(candidate.as_bytes().ct_eq(self.token.as_bytes()))
    }

    pub fn authentic(&self, value: &str) -> bool {
        value
            .strip_prefix("Bearer ")
            .is_some_and(|candidate| self.matches_token(candidate))
    }

    pub(super) fn authentic_http(&self, value: &str) -> bool {
        value.split_once(' ').is_some_and(|(scheme, candidate)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && self.matches_token(candidate.trim_start_matches(' '))
        })
    }
    pub fn tool(&self, tool: &str) -> bool {
        match tool {
            "ssh_read_file" | "ssh_list_dir" => self.grant.root.is_some(),
            "ssh_write_file" => self.grant.write,
            "ssh_exec" => self.grant.exec,
            "r_shell_ssh_connection_update"
            | "r_shell_ssh_connection_create"
            | "r_shell_ssh_connection_delete" => self.grant.manage,
            "ssh_session_open"
            | "ssh_sessions_list"
            | "ssh_session_close"
            | "ssh_stats"
            | "r_shell_ssh_connections_list"
            | "r_shell_ssh_tabs_list" => true,
            _ => false,
        }
    }
    pub fn allowed(&self, w: &PersistedWorkspace, c: &SavedConnection) -> bool {
        self.valid()
            && (self.token_only
                || self
                    .pins
                    .get(&c.id)
                    .is_some_and(|pin| fingerprint(w, c).is_ok_and(|fresh| &fresh == pin)))
    }
    pub fn check(&self, id: &str) -> Result<()> {
        ensure!(self.valid(), "grant expired or revoked");
        if self.grant.adhoc && self.adhoc.lock().unwrap().contains(id) {
            return Ok(());
        }
        let w = storage::load_workspace()?;
        ensure!(
            w.connections
                .iter()
                .any(|c| c.id == id && self.allowed(&w, c)),
            "target not granted or changed"
        );
        Ok(())
    }
    pub fn remember(&self, id: String) {
        self.adhoc.lock().unwrap().insert(id);
    }
    pub fn forget(&self, id: &str) {
        self.adhoc.lock().unwrap().remove(id);
    }
    pub async fn confirm(&self, tool: &str, summary: Value) -> Result<()> {
        let id = uuid::Uuid::new_v4().to_string();
        let info = json!({"request":id,"client":self.grant.client,"tool":tool,"summary":summary});
        let ok = if self.graphical {
            let (answer, rx) = oneshot::channel();
            {
                let mut pending = self.pending.lock().unwrap();
                pending.retain(|_, v| !v.answer.is_closed() && v.until > Instant::now());
                ensure!(pending.len() < 16, "approval queue full");
                pending.insert(
                    id.clone(),
                    Pending {
                        info,
                        until: Instant::now() + Duration::from_secs(60),
                        answer,
                    },
                );
            }
            let accepted = tokio::time::timeout(Duration::from_secs(60), rx).await;
            self.pending.lock().unwrap().remove(&id);
            matches!(accepted, Ok(Ok(true)))
        } else {
            let _serial = self.prompt.lock().await;
            let start = Instant::now();
            let decision = tokio::task::spawn_blocking(move || -> Result<bool> {
                use std::io::{BufRead, BufReader, Write};
                let mut out = std::fs::OpenOptions::new()
                    .write(true)
                    .open(if cfg!(windows) { "CONOUT$" } else { "/dev/tty" })?;
                let input = std::fs::File::open(if cfg!(windows) { "CONIN$" } else { "/dev/tty" })?;
                writeln!(
                    out,
                    "MCP: {info}\nType YES within 60s to authorize this exact action:"
                )?;
                out.flush()?;
                let mut line = String::new();
                BufReader::new(input).read_line(&mut line)?;
                Ok(line.trim() == "YES")
            })
            .await?
            .context("approval requires a local terminal or desktop")?;
            decision && start.elapsed() < Duration::from_secs(60)
        };
        ensure!(
            ok && self.valid(),
            "approval declined, cancelled or expired"
        );
        Ok(())
    }
    pub fn audit(&self, tool: &str, id: &str, status: &str) -> Result<()> {
        let path = storage::workspace_path()?.with_file_name("mcp-audit.sqlite3");
        storage::private_dir(path.parent().context("missing data directory")?)?;
        ensure!(!path.is_symlink(), "invalid audit path");
        let db = rusqlite::Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("PRAGMA trusted_schema=OFF; CREATE TABLE IF NOT EXISTS events(time INTEGER,client TEXT,tool TEXT,target TEXT,status TEXT)")?;
        let alias = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()))[..16].to_owned();
        db.execute(
            "INSERT INTO events VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![
                i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?,
                alias(&self.grant.client),
                tool,
                alias(id),
                status
            ],
        )?;
        db.execute(
            "DELETE FROM events WHERE rowid <= (SELECT max(rowid)-4096 FROM events)",
            [],
        )?;
        Ok(())
    }
}

impl McpBridge {
    /// Unscoped HTTP only. Stdio and ACP must never accept this listener.
    pub fn authenticated_http(
        mode: super::McpMode,
        client: String,
        minutes: u64,
        token: String,
        activity: Option<super::Activity>,
    ) -> Result<std::sync::Arc<Self>> {
        ensure!(
            minutes != 0,
            "persistent tokens require the desktop credential store"
        );
        Ok(std::sync::Arc::new(Self {
            mode,
            access: Access::authenticated(
                client,
                minutes,
                Zeroizing::new(token),
                activity.is_some(),
            )?,
            activity,
            sessions: Default::default(),
        }))
    }
    pub fn for_client(
        mode: super::McpMode,
        grant: Grant,
        token: String,
        graphical: bool,
    ) -> Result<std::sync::Arc<Self>> {
        Ok(std::sync::Arc::new(Self {
            mode,
            access: Access::build(grant, token, graphical)?,
            activity: None,
            sessions: Default::default(),
        }))
    }
    pub fn for_desktop(
        mode: super::McpMode,
        grant: Grant,
        activity: super::Activity,
    ) -> Result<std::sync::Arc<Self>> {
        Ok(std::sync::Arc::new(Self {
            mode,
            access: Access::build(grant, new_token(), true)?,
            sessions: Default::default(),
            activity: Some(activity),
        }))
    }
    pub fn catalog(&self) -> Vec<(String, String)> {
        super::RShellMcpServer::tool_catalog()
            .into_iter()
            .filter(|(n, _)| self.access.tool(n))
            .collect()
    }
    pub fn token_only(&self) -> bool {
        self.access.token_only
    }

    pub fn active(&self) -> bool {
        self.access.valid()
    }
    pub fn revoke(&self) {
        self.access.revoked.cancel();
        self.access.pending.lock().unwrap().clear();
    }
    pub fn approval_queue(&self) -> Vec<Value> {
        self.access
            .pending
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.until > Instant::now() && !p.answer.is_closed())
            .map(|p| p.info.clone())
            .collect()
    }
    pub fn decide(&self, id: &str, approve: bool) -> Result<()> {
        let p = self
            .access
            .pending
            .lock()
            .unwrap()
            .remove(id)
            .context("request no longer pending")?;
        ensure!(
            self.active() && Instant::now() < p.until && p.answer.send(approve).is_ok(),
            "approval expired"
        );
        Ok(())
    }
    pub fn grant(&self) -> &Grant {
        &self.access.grant
    }
    /// Only exposed to the local native settings action, never to any MCP tool.
    pub fn desktop_token(&self) -> Option<&str> {
        (self.access.graphical && self.active()).then_some(self.access.token.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_paths_are_component_bounded() {
        assert!(inside("/data/app", "/data/app/file"));
        for p in ["/data/app2", "/data/app/../x", "relative", "/data/app/x\\y"] {
            assert!(!inside("/data/app", p))
        }
    }
    #[tokio::test]
    async fn deny_by_default_and_approve_only_once() {
        let b = McpBridge::for_client(Default::default(), Default::default(), new_token(), true)
            .unwrap();
        assert!(!b.access.tool("ssh_exec") && !b.access.tool("ssh_write_file"));
        assert!(!b.access.authentic("Bearer invalid"));
        let c = b.clone();
        let t = tokio::spawn(async move { c.access.confirm("fixture", Value::Null).await });
        tokio::task::yield_now().await;
        let id = b.approval_queue()[0]["request"]
            .as_str()
            .unwrap()
            .to_owned();
        b.decide(&id, true).unwrap();
        assert!(b.decide(&id, true).is_err());
        t.await.unwrap().unwrap();
        b.revoke();
        assert!(!b.active());
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;
    #[test]
    fn revoked_or_expired_credentials_deny_before_work() {
        let token = new_token();
        let header = format!("Bearer {token}");
        let mut a = Access::build(Grant::default(), token, false).unwrap();
        assert!(a.authentic(&header));
        assert!(!a.tool("ssh_exec"));
        a.until = Some(Instant::now());
        assert!(!a.authentic(&header));
        assert!(a.check("test").is_err());
    }
}
