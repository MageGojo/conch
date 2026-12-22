//! One transactional store for CLI, desktop and MCP. A read never migrates old installations.
#[cfg(test)]
mod tests;
pub(crate) mod vault;

use crate::model::{PersistedWorkspace, SavedConnection};
use anyhow::{Context, Result, bail, ensure};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit},
};
use rand::{RngCore, rngs::OsRng};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use vault::{Staging, System, Vault};
use zeroize::Zeroizing;

pub fn workspace_path() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("cannot resolve data directory")?
        .join("r-shell/workspace.json"))
}

pub fn parse_workspace_json(contents: &str) -> Result<PersistedWorkspace> {
    let doc: serde_json::Value = serde_json::from_str(contents.trim_start_matches('\u{feff}'))?;
    ensure!(
        doc.get("connections").is_some_and(|v| v.is_array()),
        "missing connection list"
    );
    let mut w: PersistedWorkspace = serde_json::from_value(doc)?;
    // Older builds used platform names as transport names.
    for c in &mut w.connections {
        if c.protocol.eq_ignore_ascii_case("ios") || c.protocol.eq_ignore_ascii_case("android") {
            c.tags
                .push(format!("platform:{}", c.protocol.to_ascii_lowercase()));
            c.protocol = "SSH".into();
        }
        ensure!(
            matches!(
                c.protocol.to_lowercase().as_str(),
                "ssh" | "adb" | "ftp" | "ftps"
            ),
            "unsupported protocol in old workspace; original preserved"
        );
    }
    Ok(w.normalized())
}

pub fn workspace_to_json(w: &PersistedWorkspace) -> Result<String> {
    Ok(serde_json::to_string_pretty(w)?)
}

fn legacy(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("cannot read legacy workspace; refusing to overwrite"),
    }
}

fn decode(bytes: &[u8]) -> Result<PersistedWorkspace> {
    parse_workspace_json(std::str::from_utf8(bytes)?).context("无法解析旧连接库，原文件保持不变")
}

fn unique(w: &PersistedWorkspace) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    for c in &w.connections {
        ensure!(
            !c.id.trim().is_empty() && ids.insert(c.id.as_str()),
            "旧连接 ID 为空或重复，无法安全关联标签及授权。请在副本中修正后再迁移，原文件未更改"
        );
    }
    Ok(())
}

pub(crate) fn private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    ensure!(
        !fs::symlink_metadata(dir)?.is_symlink(),
        "data directory must not be a symlink"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

struct Store<'a> {
    path: PathBuf,
    vault: &'a dyn Vault,
}
fn store() -> Result<Store<'static>> {
    Ok(Store {
        path: workspace_path()?,
        vault: &System("org.conch.workspace.v1"),
    })
}

fn save_row(db: &Connection, c: &SavedConnection) -> Result<()> {
    db.execute(
        "INSERT INTO hosts(id,data,vault,has_password) VALUES (?1,?2,?3,?4)",
        params![
            c.id,
            serde_json::to_string(c)?,
            c.vault_ref,
            c.stored_password
        ],
    )?;
    Ok(())
}

fn write_all(db: &Connection, w: &PersistedWorkspace) -> Result<()> {
    unique(w)?;
    db.execute("DELETE FROM hosts", [])?;
    for c in &w.connections {
        save_row(db, c)?;
    }
    let meta = PersistedWorkspace {
        named_groups: crate::groups::names(w),
        connections: vec![],
        tabs: w.tabs.clone(),
        active_connection_id: w.active_connection_id.clone(),
        active_tab_id: w.active_tab_id.clone(),
    };
    db.execute(
        "INSERT OR REPLACE INTO state(id,data) VALUES(1,?1)",
        [workspace_to_json(&meta)?],
    )?;
    Ok(())
}

fn read_all(db: &Connection) -> Result<PersistedWorkspace> {
    let mut w: PersistedWorkspace =
        serde_json::from_str(&db.query_row("SELECT data FROM state WHERE id=1", [], |r| {
            r.get::<_, String>(0)
        })?)?;
    let mut query = db.prepare("SELECT id,data,vault,has_password FROM hosts ORDER BY rowid")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let mut c: SavedConnection = serde_json::from_str(&row.get::<_, String>(1)?)?;
        ensure!(c.id == row.get::<_, String>(0)?, "connection id mismatch");
        c.vault_ref = row.get(2)?;
        c.stored_password = row.get(3)?;
        w.connections.push(c);
    }
    Ok(w)
}

// Preserve the exact legacy bytes, including unknown fields. The key never enters SQLite.
fn archive(db: &Connection, slots: &mut Staging<'_>, bytes: &[u8]) -> Result<()> {
    let mut key = Zeroizing::new([0u8; 32]);
    let mut nonce = [0u8; 24];
    OsRng.fill_bytes(key.as_mut());
    OsRng.fill_bytes(&mut nonce);
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
        .map_err(|_| anyhow::anyhow!("invalid backup key"))?;
    let data = cipher
        .encrypt(XNonce::from_slice(&nonce), bytes)
        .map_err(|_| anyhow::anyhow!("cannot seal legacy backup"))?;
    let id = slots.store(key.as_ref())?;
    db.execute(
        "INSERT INTO original VALUES(1,?1,?2,?3,?4)",
        params![id, nonce.as_slice(), data, Sha256::digest(bytes).as_slice()],
    )?;
    Ok(())
}

fn recover(db: &Connection, vault: &dyn Vault) -> Result<Zeroizing<Vec<u8>>> {
    let (id, nonce, data, hash) = db
        .query_row(
            "SELECT vault,nonce,content,digest FROM original WHERE id=1",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                ))
            },
        )
        .context("no legacy workspace backup")?;
    ensure!(nonce.len() == 24, "invalid legacy backup");
    let cipher = XChaCha20Poly1305::new_from_slice(&vault.get(&id)?)
        .map_err(|_| anyhow::anyhow!("cannot unlock backup"))?;
    let bytes = Zeroizing::new(
        cipher
            .decrypt(XNonce::from_slice(&nonce), data.as_slice())
            .map_err(|_| anyhow::anyhow!("cannot verify backup"))?,
    );
    ensure!(
        Sha256::digest(&*bytes).as_slice() == hash,
        "backup integrity failure"
    );
    Ok(bytes)
}

impl Store<'_> {
    fn open(&self) -> Result<Connection> {
        private_dir(self.path.parent().context("missing data directory")?)?;
        let path = self.path.with_file_name("workspace.sqlite3");
        ensure!(!path.is_symlink(), "workspace must not be a symlink");
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(15))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")?;
        Ok(db)
    }
    fn inspect<T>(&self, op: impl FnOnce(&mut PersistedWorkspace) -> Result<T>) -> Result<T> {
        let mut db = self.open()?;
        let tx = db.transaction()?;
        let mut w = match tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? {
            0 => match legacy(&self.path)? {
                Some(data) => decode(&data)?,
                None => PersistedWorkspace::default(),
            },
            1 => read_all(&tx)?,
            _ => bail!("newer workspace version; upgrade Conch"),
        };
        unique(&w)?;
        op(&mut w)
    }
    fn edit<T>(
        &self,
        op: impl FnOnce(&mut PersistedWorkspace, &mut Staging<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut slots = Staging::new(self.vault);
        let version = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
        let mut w = match version {
            0 => {
                tx.execute_batch("CREATE TABLE hosts(id TEXT PRIMARY KEY NOT NULL,data TEXT NOT NULL,vault TEXT UNIQUE,has_password INTEGER NOT NULL);
                CREATE TABLE state(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
                CREATE TABLE original(id INTEGER PRIMARY KEY CHECK(id=1),vault TEXT NOT NULL,nonce BLOB NOT NULL,content BLOB NOT NULL,digest BLOB NOT NULL);
                PRAGMA user_version=1;")?;
                match legacy(&self.path)? {
                    Some(bytes) => {
                        ensure!(
                            !self.path.is_symlink(),
                            "refusing to retire a symlinked workspace"
                        );
                        let mut old = decode(&bytes)?;
                        unique(&old)?;
                        archive(&tx, &mut slots, &bytes)?;
                        ensure!(
                            recover(&tx, self.vault)?.as_slice() == bytes.as_slice(),
                            "backup mismatch"
                        );
                        for c in &mut old.connections {
                            slots.replace(c)?;
                        }
                        old
                    }
                    None => PersistedWorkspace::default(),
                }
            }
            1 => read_all(&tx)?,
            _ => bail!("newer workspace version; upgrade Conch"),
        };
        w.named_groups = crate::groups::names(&w);
        let result = op(&mut w, &mut slots)?;
        write_all(&tx, &w)?;
        let retire = legacy(&self.path)?;
        if let Some(bytes) = &retire {
            let old = tx
                .query_row("SELECT digest FROM original WHERE id=1", [], |r| {
                    r.get::<_, Vec<u8>>(0)
                })
                .optional()?;
            ensure!(
                old.as_deref() == Some(Sha256::digest(&**bytes).as_slice()),
                "legacy workspace changed externally; changes not applied"
            );
            ensure!(
                recover(&tx, self.vault)?.as_slice() == bytes.as_slice(),
                "legacy backup mismatch"
            );
        }
        tx.commit()?;
        slots.committed();
        // Re-check after commit. Never discard a later edit from an older client.
        if let Some(expected) = retire {
            let cleanup = || -> Result<()> {
                if let Some(current) = legacy(&self.path)? {
                    ensure!(
                        current == expected && !self.path.is_symlink(),
                        "legacy data changed"
                    );
                    fs::remove_file(&self.path)?;
                }
                Ok(())
            };
            if cleanup().is_err() {
                eprintln!("warning: migration committed; legacy file retained, close old clients");
            }
        }
        Ok(result)
    }
}

pub fn load_workspace() -> Result<PersistedWorkspace> {
    store()?.inspect(|w| Ok(std::mem::take(w)))
}

pub fn migrate() -> Result<usize> {
    store()?.edit(|w, _| Ok(w.connections.len()))
}

/// Explicit, owner-only recovery to a NEW file. Never overwrite a current workspace.
pub fn export_original(dest: &Path) -> Result<()> {
    let store = store()?;
    ensure!(dest != store.path, "choose a different recovery path");
    let original = recover(&store.open()?, store.vault)?;
    let mut tmp = tempfile::NamedTempFile::new_in(
        dest.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    tmp.write_all(&original)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dest)?;
    Ok(())
}

pub(crate) fn resolve(reference: &str, by_name: bool) -> Result<SavedConnection> {
    let store = store()?;
    store.inspect(|w| {
        let mut c = crate::connections::select(&w.connections, reference, by_name)?.clone();
        Staging::new(store.vault).hydrate(&mut c)?;
        Ok(c)
    })
}

pub(crate) fn insert(mut c: SavedConnection) -> Result<SavedConnection> {
    store()?.edit(|w, slots| {
        slots.replace(&mut c)?;
        w.active_connection_id = Some(c.id.clone());
        w.connections.push(c.clone());
        Ok(c)
    })
}

pub(crate) fn patch(
    id: &str,
    change: crate::connections::ConnectionPatch,
) -> Result<SavedConnection> {
    store()?.edit(|w, slots| {
        let c = w
            .connections
            .iter_mut()
            .find(|c| c.id == id)
            .context("connection not found")?;
        let secrets = change.password.is_some() || change.passphrase.is_some();
        if secrets {
            slots.hydrate(c)?;
        }
        crate::connections::apply_patch(c, change)?;
        if secrets {
            slots.replace(c)?;
        }
        Ok(c.clone())
    })
}

pub(crate) fn remove(id: &str) -> Result<SavedConnection> {
    store()?.edit(|w, slots| {
        let removed = crate::connections::remove_from(w, id)?;
        slots.remove(&removed);
        if w.active_tab_id
            .as_ref()
            .is_some_and(|t| !w.tabs.iter().any(|v| v.id == *t))
        {
            w.active_tab_id = w.tabs.first().map(|t| t.id.clone());
        }
        Ok(removed)
    })
}

pub(crate) fn import_connections(rows: Vec<SavedConnection>) -> Result<()> {
    store()?.edit(|w, _| {
        for row in &rows {
            ensure!(
                !w.connections
                    .iter()
                    .any(|c| c.name == row.name || c.id == row.name),
                "connection name already in use; nothing imported"
            );
        }
        if w.active_connection_id.is_none() {
            w.active_connection_id = rows.first().map(|c| c.id.clone());
        }
        w.connections.extend(rows);
        Ok(())
    })
}

pub fn update_group(change: crate::groups::Change) -> Result<()> {
    store()?.edit(|w, _| crate::groups::apply(w, change))
}
