//! Explicit foreground OpenSSH host. No system service changes, elevation or firewall rules.
use anyhow::{Context, Result, bail, ensure};
use russh::keys::{HashAlg, PublicKey};
use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

pub struct Office {
    child: Child,
    _authorization: tempfile::TempDir,
    pub address: SocketAddr,
    pub user: String,
    pub fingerprint: String,
}

fn program(name: &str) -> Result<PathBuf> {
    #[cfg(unix)]
    let paths = vec![
        PathBuf::from("/usr/sbin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/usr/local/sbin"),
        PathBuf::from("/opt/homebrew/sbin"),
    ];
    #[cfg(windows)]
    let paths = vec![
        PathBuf::from(std::env::var_os("SystemRoot").context("missing SystemRoot")?)
            .join("System32/OpenSSH"),
    ];
    #[cfg(windows)]
    let name = &format!("{name}.exe");
    paths
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .context("未找到系统 OpenSSH Server 或 ssh-keygen，请先安装系统 OpenSSH 组件")
}

async fn account() -> Result<String> {
    #[cfg(unix)]
    let name = {
        let out = Command::new("/usr/bin/id").arg("-un").output().await?;
        ensure!(out.status.success(), "cannot identify local account");
        String::from_utf8(out.stdout)?.trim().to_string()
    };
    #[cfg(windows)]
    let name = std::env::var("USERNAME")?.to_ascii_lowercase();
    ensure!(
        !name.is_empty()
            && name != "root"
            && name != "administrator"
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)),
        "请使用普通本地账户启动"
    );
    Ok(name)
}

fn validate(address: SocketAddr) -> Result<()> {
    let ip = address.ip();
    let ok = match ip {
        IpAddr::V4(v) => {
            v.is_loopback()
                || v.is_private()
                || (v.octets()[0] == 100 && (64..=127).contains(&v.octets()[1]))
        }
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local(),
    };
    ensure!(
        ok && !ip.is_unspecified() && address.port() >= 1024,
        "请选择本机回环、局域网或 VPN 地址，端口 1024–65535"
    );
    Ok(())
}

fn public_key(text: &str) -> Result<PublicKey> {
    let trimmed = text.trim();
    ensure!(
        trimmed.len() < 16384
            && !trimmed.contains(['\r', '\n'])
            && !trimmed.contains("PRIVATE KEY"),
        "请只提供一把客户端公钥"
    );
    PublicKey::from_openssh(trimmed)
        .map_err(|_| anyhow::anyhow!("需要一行 OpenSSH 格式的客户端公钥"))
}

fn options(user: &str, address: SocketAddr, authorized: &Path) -> Result<Vec<String>> {
    let path = authorized.to_str().context("invalid key file path")?;
    ensure!(
        !path.contains(['"', '\n', '\r', '%']),
        "invalid key directory"
    );
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    let mut rules = vec![
        format!("ListenAddress={address}"),
        format!("AllowUsers={user}"),
        format!("AuthorizedKeysFile=\"{path}\""),
    ];
    rules.extend(
        [
            "AuthenticationMethods=publickey",
            "PasswordAuthentication=no",
            "KbdInteractiveAuthentication=no",
            "PubkeyAuthentication=yes",
            "PermitRootLogin=no",
            "PermitEmptyPasswords=no",
            "StrictModes=yes",
            "DisableForwarding=yes",
            "PermitUserRC=no",
            "PermitUserEnvironment=no",
            "LoginGraceTime=30",
            "MaxAuthTries=3",
            "MaxSessions=4",
            "PidFile=none",
            "Subsystem=sftp internal-sftp",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    Ok(rules)
}

impl Office {
    pub async fn start(address: SocketAddr, client_public_key: &str) -> Result<Self> {
        validate(address)?;
        let client = public_key(client_public_key)?;
        let user = account().await?;
        let daemon = program("sshd")?.canonicalize()?;
        let root = crate::storage::workspace_path()?.with_file_name("office");
        crate::storage::private_dir(&root)?;
        let host = root.join("host_ed25519");
        let generator = program("ssh-keygen")?;
        if !host.try_exists()? {
            let staging = tempfile::tempdir_in(&root)?;
            let new_key = staging.path().join("host");
            let out = Command::new(&generator)
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(&new_key)
                .stdin(Stdio::null())
                .output()
                .await?;
            ensure!(
                out.status.success(),
                "cannot generate dedicated OpenSSH host identity"
            );
            std::fs::hard_link(&new_key, &host).context("cannot install office host identity")?;
        }
        ensure!(
            !host.is_symlink() && host.is_file(),
            "invalid office identity"
        );
        let output = Command::new(&generator)
            .args(["-y", "-f"])
            .arg(&host)
            .stdin(Stdio::null())
            .output()
            .await?;
        ensure!(output.status.success(), "cannot read office host identity");
        let fingerprint = public_key(std::str::from_utf8(&output.stdout)?)?
            .fingerprint(HashAlg::Sha256)
            .to_string();

        let auth = tempfile::tempdir_in(&root)?;
        crate::storage::private_dir(auth.path())?;
        let path = auth.path().join("authorized_keys");
        std::fs::write(&path, format!("{}\n", client.to_openssh()?))?;
        let rules = options(&user, address, &path)?;
        let launch = |mode: &str| {
            let mut c = Command::new(&daemon);
            c.args([
                mode,
                "-e",
                "-f",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
                "-h",
            ])
            .arg(&host);
            for rule in &rules {
                c.arg("-o").arg(rule);
            }
            c.stdin(Stdio::null()).kill_on_drop(true);
            c
        };
        let preflight = launch("-t").output().await?;
        if !preflight.status.success() {
            bail!(
                "OpenSSH 配置预检失败：{}",
                String::from_utf8_lossy(&preflight.stderr).trim()
            );
        }
        let mut child = launch("-D").spawn()?;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        ensure!(
            child.try_wait()?.is_none(),
            "OpenSSH 未能监听，请检查端口、本机地址和系统权限"
        );
        Ok(Self {
            child,
            _authorization: auth,
            address,
            user,
            fingerprint,
        })
    }
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn stop(mut self) -> Result<()> {
        if self.child.try_wait()?.is_none() {
            self.child.kill().await?;
        }
        Ok(())
    }
    pub async fn wait(mut self, stop: CancellationToken) -> Result<()> {
        tokio::select! {
            _=stop.cancelled()=>self.stop().await,
            status=self.child.wait()=>{ensure!(status?.success(),"OpenSSH stopped unexpectedly");Ok(())}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn office_is_explicit_and_key_only() {
        for addr in [
            "0.0.0.0:2222",
            "[::]:2222",
            "127.0.0.1:22",
            "203.0.113.1:2222",
        ] {
            assert!(validate(addr.parse().unwrap()).is_err());
        }
        let addr = "192.168.10.7:2222".parse().unwrap();
        validate(addr).unwrap();
        let rules = options("test", addr, Path::new("dir with space/keys")).unwrap();
        for rule in [
            "AuthenticationMethods=publickey",
            "PasswordAuthentication=no",
            "DisableForwarding=yes",
            "AllowUsers=test",
        ] {
            assert!(rules.iter().any(|r| r == rule));
        }
        assert!(public_key("-----BEGIN OPENSSH PRIVATE KEY-----").is_err());
        assert!(public_key("ssh-ed25519 AAA\nssh-ed25519 BBB").is_err());
    }
}
