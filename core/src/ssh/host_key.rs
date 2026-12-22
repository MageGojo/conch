//! Host-key rotation: ask only on a foreground desktop connection. A confirmation
//! is consumed by a second SSH handshake, never by re-running a user command.
use anyhow::{Context, Result, bail, ensure};
use russh::keys::{self, HashAlg, PublicKey};
use sha2::{Digest, Sha256};
use std::{
    fmt, fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

pub struct Question {
    pub detail: String,
    pub answer: oneshot::Sender<bool>,
}

tokio::task_local! {
    static REVIEW: mpsc::Sender<Question>;
}

pub async fn with_review<T>(requests: mpsc::Sender<Question>, work: impl Future<Output = T>) -> T {
    REVIEW.scope(requests, work).await
}

pub(crate) fn interactive() -> bool {
    REVIEW.try_with(|_| ()).is_ok()
}

#[derive(Clone)]
pub(super) struct Change {
    host: String,
    port: u16,
    file: PathBuf,
    digest: [u8; 32],
    previous: Vec<(usize, PublicKey)>,
    presented: PublicKey,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SSH host key changed (known_hosts line {}); presented {} {}",
            self.previous[0].0,
            self.presented.algorithm(),
            self.presented.fingerprint(HashAlg::Sha256)
        )
    }
}
impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for Change {}

fn snapshot(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).context("cannot read known_hosts")?;
    ensure!(meta.is_file(), "known_hosts 必须是普通文件，未修改");
    fs::read(path).context("cannot read known_hosts")
}
fn label(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

impl Change {
    pub(super) fn detect(host: &str, port: u16, key: &PublicKey) -> Result<Self> {
        let file = std::env::home_dir()
            .context("missing home")?
            .join(".ssh/known_hosts");
        Self::from_path(host, port, key, file)
    }

    fn from_path(host: &str, port: u16, key: &PublicKey, file: PathBuf) -> Result<Self> {
        ensure!(
            !host.starts_with(['|', '@', '#', '!'])
                && !host.chars().any(|c| c.is_control()
                    || c.is_whitespace()
                    || matches!(c, ',' | '*' | '?' | '\u{202e}' | '\u{2066}'..='\u{2069}')),
            "invalid SSH endpoint"
        );
        let bytes = snapshot(&file)?;
        let digest = Sha256::digest(&bytes).into();
        let mut previous = keys::known_hosts::known_host_keys_path(host, port, &file)?;
        // russh skips comment lines before incrementing its record number.
        // Translate back to physical lines and verify the original key, so a
        // different parser or a concurrent edit cannot redirect a replacement.
        let lines = std::str::from_utf8(&bytes)?
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.starts_with('#'))
            .collect::<Vec<_>>();
        for (n, k) in &mut previous {
            let (i, line) = lines.get(*n - 1).context("known_hosts 行号不匹配")?;
            let encoded = line
                .split_whitespace()
                .nth(2)
                .context("known_hosts 记录不完整")?;
            ensure!(
                &keys::parse_public_key_base64(encoded)? == k,
                "known_hosts 内容不匹配"
            );
            *n = *i + 1;
        }
        ensure!(
            !previous.is_empty(),
            "known_hosts changed during verification; reconnect"
        );
        // Other algorithms have their own records. Only replace conflicts of
        // the offered type. For a newly offered algorithm retain all old ones.
        if previous
            .iter()
            .any(|(_, k)| k.algorithm() == key.algorithm())
        {
            previous.retain(|(_, k)| k.algorithm() == key.algorithm());
        }
        ensure!(
            previous.iter().any(|(_, k)| k != key),
            "known_hosts changed during verification; reconnect"
        );
        Ok(Self {
            host: host.to_owned(),
            port,
            file,
            digest,
            previous,
            presented: key.clone(),
        })
    }

    async fn ask(&self) -> Result<()> {
        let old = self
            .previous
            .iter()
            .map(|(_, k)| format!("{}  {}", k.algorithm(), k.fingerprint(HashAlg::Sha256)))
            .collect::<Vec<_>>()
            .join("\n");
        let detail = format!(
            "主机：{}  ·  端口 {}\n\n原指纹：\n{}\n\n新指纹：\n{}  {}\n\n设备重装或地址变化可能导致密钥变更，也可能连到了其他设备。请通过可信渠道核对新指纹。确认后只更新此主机并继续使用原登录方式。",
            self.host,
            self.port,
            old,
            self.presented.algorithm(),
            self.presented.fingerprint(HashAlg::Sha256)
        );
        let (answer, rx) = oneshot::channel();
        let sent = REVIEW
            .try_with(|tx| tx.try_send(Question { detail, answer }))
            .is_ok_and(|r| r.is_ok());
        ensure!(sent, "无法显示密钥确认窗口，未修改信任记录");
        let allow = tokio::time::timeout(Duration::from_secs(90), rx).await;
        ensure!(
            matches!(allow, Ok(Ok(true))),
            "已取消或确认超时，未更新 SSH 主机密钥"
        );
        Ok(())
    }

    pub(super) async fn confirm(err: anyhow::Error) -> Result<Self> {
        if !interactive() {
            return Err(err);
        }
        let change = err.downcast::<Self>()?;
        change.ask().await?;
        Ok(change)
    }

    // No host, key material, file name or line number is accepted from the UI.
    pub(super) fn commit(self, host: &str, port: u16, presented: &PublicKey) -> Result<()> {
        ensure!(
            self.host == host && self.port == port && &self.presented == presented,
            "确认后服务器密钥再次变化，未更新，请重新连接"
        );
        let lock = fs::File::open(&self.file)?;
        lock.try_lock().context("known_hosts 正在使用，请重试")?;
        let original = snapshot(&self.file)?;
        ensure!(
            <[u8; 32]>::from(Sha256::digest(&original)) == self.digest,
            "known_hosts 已变化，未覆盖，请重新连接"
        );
        let updated = self.rewrite(std::str::from_utf8(&original)?)?;
        let mut tmp =
            tempfile::NamedTempFile::new_in(self.file.parent().context("missing SSH directory")?)?;
        tmp.write_all(updated.as_bytes())?;
        tmp.as_file().sync_all()?;
        ensure!(
            keys::check_known_hosts_path(host, port, presented, tmp.path())?,
            "无法验证新密钥，未更新"
        );
        ensure!(
            snapshot(&self.file)? == original,
            "known_hosts 已变化，未覆盖，请重新连接"
        );
        tmp.persist(&self.file).context("不能保存 known_hosts")?;
        Ok(())
    }

    fn rewrite(&self, original: &str) -> Result<String> {
        let name = label(&self.host, self.port);
        let mut out = String::new();
        let mut target = None;
        for (index, line) in original.split_inclusive('\n').enumerate() {
            let Some((_, key)) = self.previous.iter().find(|(n, _)| *n == index + 1) else {
                out.push_str(line);
                continue;
            };
            let Some((hosts, suffix)) = line.split_once(' ') else {
                bail!("无法安全更新 known_hosts")
            };
            let selector = if hosts.starts_with("|1|") && !hosts.contains(',') {
                hosts
            } else {
                ensure!(hosts.split(',').any(|h| h == name), "不能安全拆分主机别名");
                name.as_str()
            };
            target.get_or_insert(selector);
            if key.algorithm() != self.presented.algorithm() {
                out.push_str(line);
                continue;
            }
            let others = hosts
                .split(',')
                .filter(|h| *h != selector)
                .collect::<Vec<_>>();
            if !others.is_empty() {
                out.push_str(&others.join(","));
                out.push(' ');
                out.push_str(suffix);
            }
        }
        let target = target.context("找不到原主机记录")?;
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        use keys::PublicKeyBase64;
        out.push_str(&format!(
            "{} {} {}\n",
            target,
            self.presented.algorithm(),
            self.presented.public_key_base64()
        ));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key() -> PublicKey {
        keys::PrivateKey::random(&mut rand10::rng(), keys::Algorithm::Ed25519)
            .unwrap()
            .public_key()
            .clone()
    }
    #[test]
    fn rotation_keeps_sibling_aliases_and_other_ports() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("known_hosts");
        let old = key();
        let next = key();
        let before = format!(
            "# comment\n\nhost.test,alias.test {} note\n[host.test]:2200 {}\n",
            old.to_openssh()?,
            old.to_openssh()?
        );
        fs::write(&file, &before)?;
        let review = Change::from_path("host.test", 22, &next, file.clone())?;
        review.commit("host.test", 22, &next)?;
        assert!(keys::check_known_hosts_path("host.test", 22, &next, &file)?);
        assert!(keys::check_known_hosts_path("alias.test", 22, &old, &file)?);
        assert!(keys::check_known_hosts_path(
            "host.test",
            2200,
            &old,
            &file
        )?);
        assert!(fs::read_to_string(file)?.contains(" note\n"));
        Ok(())
    }
    #[test]
    fn wrong_host_changed_peer_or_concurrent_edit_never_updates_trust() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("known_hosts");
        let old = key();
        let next = key();
        let before = format!("host.test {}\n", old.to_openssh()?);
        fs::write(&file, &before)?;
        let review = Change::from_path("host.test", 22, &next, file.clone())?;
        assert!(review.clone().commit("different.test", 22, &next).is_err());
        assert!(review.clone().commit("host.test", 23, &next).is_err());
        assert!(review.clone().commit("host.test", 22, &key()).is_err());
        assert_eq!(fs::read_to_string(&file)?, before);
        let edited = format!("{before}# a later edit\n");
        fs::write(&file, &edited)?;
        assert!(review.commit("host.test", 22, &next).is_err());
        assert_eq!(fs::read_to_string(file)?, edited);
        Ok(())
    }
}
