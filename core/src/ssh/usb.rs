//! Local USB forwards belong to live SSH transports. Never stop a process
//! discovered by port or by name: only reap Child handles we created.
use crate::model::SavedConnection;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    env,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};
use tokio::net::TcpStream;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    device_port: u16,
    device: Option<String>,
}

fn legacy_port(note: &str, local: u16) -> Option<u16> {
    // Only two decimal port numbers. Never execute text from a profile.
    let note = note.to_ascii_lowercase();
    let mut parts = note
        .split_once("iproxy")?
        .1
        .trim_start()
        .splitn(2, |c: char| !c.is_ascii_digit());
    if parts.next()?.parse::<u16>().ok()? != local {
        return None;
    }
    let tail = parts
        .next()?
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '>' | '→'));
    tail.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn valid_device(id: &str) -> bool {
    (8..=80).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(crate) fn saved(c: &SavedConnection) -> Result<Option<Mapping>> {
    if !matches!(
        c.host.trim().to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    ) || c
        .tags
        .iter()
        .any(|v| v.starts_with("jump:") || v.eq_ignore_ascii_case("usb:off"))
    {
        return Ok(None);
    }
    let mut port = None;
    let mut device = None;
    let mut enabled = false;
    for tag in &c.tags {
        let tag = tag.trim();
        if matches!(
            tag.to_ascii_lowercase().as_str(),
            "ios" | "platform:ios" | "usb" | "usb:on"
        ) {
            enabled = true;
        }
        if let Some(p) = tag.strip_prefix("usb-port:") {
            ensure!(port.is_none(), "重复的 USB 设备端口");
            port = Some(p.parse::<u16>().context("USB 设备端口应为 1–65535")?);
        }
        if let Some(id) = tag.strip_prefix("usb-udid:") {
            ensure!(
                device.is_none() && valid_device(id),
                "USB 设备标识无效或重复"
            );
            device = Some(id.to_owned());
        }
    }
    let legacy = legacy_port(&c.description, c.port);
    if !(enabled || port.is_some() || device.is_some() || legacy.is_some()) {
        return Ok(None);
    }
    let device_port = port.or(legacy).unwrap_or(22);
    ensure!(device_port > 0 && c.port > 0, "USB 转发端口不能为零");
    Ok(Some(Mapping {
        device_port,
        device,
    }))
}

fn program(name: &str) -> Option<PathBuf> {
    let filename = format!("{name}{}", env::consts::EXE_SUFFIX);
    let paths = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&paths)
        .filter(|dir| dir.is_absolute())
        .chain(
            ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
                .into_iter()
                .map(PathBuf::from),
        )
        .map(|dir| dir.join(&filename))
        .find(|p| p.is_file())
}

async fn device_for(mapping: &Mapping) -> Result<Option<String>> {
    if mapping.device.is_some() {
        return Ok(mapping.device.clone());
    }
    let Some(list) = program("idevice_id") else {
        return Ok(None);
    };
    // A USB reconnect can briefly leave the mux list empty or unavailable.
    // Never treat ambiguity or malformed output as a transient absence.
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut delays = [0, 350, 650].into_iter().peekable();
        while let Some(delay_ms) = delays.next() {
            if delay_ms != 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let output = tokio::process::Command::new(&list)
                .arg("-l")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output()
                .await
                .context("无法运行 USB 设备检测")?;
            if !output.status.success() {
                if delays.peek().is_none() {
                    bail!("USB 设备检测失败，尚未验证密码");
                }
                continue;
            }
            let text = std::str::from_utf8(&output.stdout)?;
            let mut ids = text.lines().map(str::trim).filter(|id| !id.is_empty());
            let Some(id) = ids.next() else {
                continue;
            };
            ensure!(
                ids.next().is_none(),
                "已连接多台设备，请为此连接指定 usb-udid 标签以免连错"
            );
            ensure!(valid_device(id), "USB 设备标识格式异常");
            return Ok(Some(id.to_owned()));
        }
        bail!("没有检测到 USB 设备，尚未验证密码。请检查数据线及手机连接")
    })
    .await
    .context("USB 设备检测超时，尚未验证密码")?
}

struct Proxy {
    mapping: Mapping,
    child: Mutex<Child>,
}
impl Proxy {
    fn alive(&self) -> Result<bool> {
        Ok(self.child.lock().unwrap().try_wait()?.is_none())
    }
    fn stop(&self) {
        if let Ok(mut c) = self.child.lock()
            && let Ok(None) = c.try_wait()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop()
    }
}

static OWNED: LazyLock<Mutex<HashMap<u16, Weak<Proxy>>>> = LazyLock::new(Default::default);

/// Called on normal application quit, even when a PTY still owns the transport.
pub fn shutdown() {
    let owned = std::mem::take(&mut *OWNED.lock().unwrap());
    for proxy in owned.values().filter_map(Weak::upgrade) {
        proxy.stop();
    }
}

fn reserve(port: u16, mapping: Mapping, program: PathBuf) -> Result<Arc<Proxy>> {
    let mut map = OWNED.lock().unwrap();
    map.retain(|_, v| v.strong_count() > 0);
    if let Some(proxy) = map.get(&port).and_then(Weak::upgrade)
        && proxy.alive()?
    {
        ensure!(
            proxy.mapping == mapping,
            "USB 端口 {port} 已被另一设备或映射占用"
        );
        return Ok(proxy);
    }
    // Fail closed on a foreign listener rather than sending a password to it.
    drop(
        TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .with_context(|| format!("本机端口 {port} 已被占用，未接管外部进程"))?,
    );
    let mut cmd = Command::new(program);
    cmd.args(["-l", "-s", "127.0.0.1"]);
    if let Some(id) = &mapping.device {
        cmd.arg("-u").arg(id);
    }
    let child = cmd
        .arg(format!("{port}:{}", mapping.device_port))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_remove("CONCH_MCP_TOKEN")
        .env_remove("CONCH_ACP_TOKEN")
        .spawn()
        .context("无法启动 iproxy")?;
    let proxy = Arc::new(Proxy {
        mapping,
        child: Mutex::new(child),
    });
    map.insert(port, Arc::downgrade(&proxy));
    Ok(proxy)
}

// One lease per SSH connection; its transport owns the strong reference.
// An explicit disconnect can also return the lease via Owner, even if other
// references keep an SSH channel alive.
pub(super) struct Lease {
    port: u16,
    proxy: Mutex<Option<Arc<Proxy>>>,
}
pub(super) struct Owner(Weak<Lease>);
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(lease) = self.0.upgrade() {
            lease.proxy.lock().unwrap().take();
        }
    }
}
impl Lease {
    pub(super) async fn open(port: u16, mapping: &Mapping) -> Result<(Owner, Arc<Self>)> {
        let tool = program("iproxy").context("未找到 iproxy，请安装 libusbmuxd")?;
        let mut mapped = mapping.clone();
        mapped.device = device_for(mapping).await?;
        let proxy = reserve(port, mapped, tool)?;
        let lease = Arc::new(Self {
            port,
            proxy: Mutex::new(Some(proxy)),
        });
        Ok((Owner(Arc::downgrade(&lease)), lease))
    }
    pub(super) fn is_pinned(&self) -> bool {
        self.proxy
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|proxy| proxy.mapping.device.is_some())
    }

    pub(super) async fn stream(&self) -> Result<TcpStream> {
        let proxy = self
            .proxy
            .lock()
            .unwrap()
            .clone()
            .context("USB 转发已关闭")?;
        // Reuse the first successful TCP connection for SSH. Do not make
        // a throwaway connection to the phone to probe readiness.
        for _ in 0..60 {
            ensure!(proxy.alive()?, "iproxy 已退出，请检查设备连接及端口");
            match TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await {
                Ok(s) => {
                    ensure!(proxy.alive()?, "iproxy 启动失败");
                    return Ok(s);
                }
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    tokio::time::sleep(Duration::from_millis(45)).await
                }
                Err(e) => return Err(e).context("无法连接本机 USB 转发端口"),
            }
        }
        bail!("iproxy 未能在本机端口 {} 就绪", self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_and_tagged_mappings_are_local_and_explicit() {
        let mut c:SavedConnection=serde_json::from_value(serde_json::json!({
            "id":"demo","host":"127.0.0.1","name":"Phone","port":2222,"username":"test","tags":["ios"],
            "description":"USB iproxy 2222→44 (example)"
        })).unwrap();
        assert_eq!(saved(&c).unwrap().unwrap().device_port, 44);
        c.port = 2223;
        c.description = "iproxy 2223→22".into();
        assert_eq!(saved(&c).unwrap().unwrap().device_port, 22);
        c.tags.push("usb-port:2022".into());
        assert_eq!(saved(&c).unwrap().unwrap().device_port, 2022);
        c.host = "example.invalid".into();
        assert!(saved(&c).unwrap().is_none());
        c.host = "localhost".into();
        c.tags.push("jump:gateway".into());
        assert!(saved(&c).unwrap().is_none());
        c.tags = vec!["ios".into(), "usb:off".into()];
        assert!(saved(&c).unwrap().is_none());
        c.tags.clear();
        c.description.clear();
        assert!(saved(&c).unwrap().is_none());
        c.tags.push("usb-port:44; touch a".into());
        assert!(saved(&c).is_err());
    }
}
