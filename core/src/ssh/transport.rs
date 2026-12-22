//! Authenticated SSH transport, optional agent and jump chain.
use super::*;
use crate::command::{Capture, CommandResult};
use anyhow::{Context, bail, ensure};
use russh::keys::{self, PrivateKeyWithHashAlg, PublicKeyOrCertificate};

impl client::Handler for Client {
    type Error = anyhow::Error;
    async fn check_server_key(
        &mut self,
        presented: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        if self.insecure {
            return Ok(true);
        }
        let PublicKeyOrCertificate::PublicKey { key, .. } = presented else {
            return Ok(false);
        };
        if let Some(approved) = self.approved.take() {
            approved.commit(&self.host, self.port, key)?;
            return Ok(true);
        }
        match keys::check_known_hosts(&self.host, self.port, key) {
            Ok(true) => Ok(true),
            Ok(false) => {
                // Do not silently trust a new algorithm on a known host.
                if !keys::known_hosts::known_host_keys(&self.host, self.port)
                    .context("cannot read known_hosts")?
                    .is_empty()
                {
                    return Err(host_key::Change::detect(&self.host, self.port, key)?.into());
                }
                if keys::known_hosts::learn_known_hosts(&self.host, self.port, key).is_err()
                    || !matches!(
                        keys::check_known_hosts(&self.host, self.port, key),
                        Ok(true)
                    )
                {
                    bail!("could not persist and verify SSH host key in known_hosts");
                }
                Ok(true)
            }
            Err(keys::Error::KeyChanged { .. }) => {
                Err(host_key::Change::detect(&self.host, self.port, key)?.into())
            }
            Err(err) => Err(err).context("cannot read known_hosts"),
        }
    }
}

type Handle = client::Handle<Client>;
async fn password_auth(h: &mut Handle, user: &str, password: &str) -> Result<bool> {
    if h.authenticate_password(user, password).await?.success() {
        return Ok(true);
    }
    use client::KeyboardInteractiveAuthResponse as K;
    let mut answer = h
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await?;
    for _ in 0..4 {
        match answer {
            K::Success => return Ok(true),
            K::Failure { .. } => return Ok(false),
            K::InfoRequest { prompts, .. } => {
                ensure!(
                    prompts.len() == 1 && !prompts[0].echo,
                    "interactive authentication requires a separate response"
                );
                answer = h
                    .authenticate_keyboard_interactive_respond(vec![password.to_owned()])
                    .await?;
            }
        }
    }
    Ok(false)
}

#[cfg(any(unix, windows))]
async fn agent_auth(h: &mut Handle, user: &str) -> Result<bool> {
    use keys::agent::{AgentIdentity, client::AgentClient};
    #[cfg(unix)]
    let mut agent = AgentClient::connect_env()
        .await
        .context("SSH agent unavailable; check SSH_AUTH_SOCK")?;
    #[cfg(windows)]
    let mut agent = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
        .await
        .context("OpenSSH Agent unavailable")?;
    let hash = h.best_supported_rsa_hash().await?.flatten();
    for identity in agent.request_identities().await? {
        let result = match identity {
            AgentIdentity::PublicKey { key, .. } => {
                h.authenticate_publickey_with(user, key, hash, &mut agent)
                    .await?
            }
            AgentIdentity::Certificate { certificate, .. } => {
                h.authenticate_certificate_with(user, certificate, hash, &mut agent)
                    .await?
            }
        };
        if result.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn usb_interrupted(err: &anyhow::Error) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
    match err.downcast_ref::<russh::Error>() {
        Some(russh::Error::Disconnect) => true,
        Some(russh::Error::IO(e)) => matches!(
            e.kind(),
            BrokenPipe | ConnectionAborted | ConnectionReset | UnexpectedEof
        ),
        _ => false,
    }
}

async fn dial(
    config: &SshConfig,
    via: Option<&Handle>,
    approved: Option<host_key::Change>,
    usb: Option<Arc<usb::Lease>>,
) -> Result<Handle> {
    ensure!(
        config.port > 0
            && !config.host.is_empty()
            && !config.host.contains(['\n', '\r', ' ', '\t', ',', '*', '?']),
        "invalid SSH endpoint"
    );
    let key = match &config.auth_method {
        AuthMethod::PublicKey {
            key_path,
            passphrase,
        } => Some(load_private_key(key_path, passphrase.as_deref())?),
        _ => None,
    };
    let settings = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        ..Default::default()
    });
    let handler = |approved| Client {
        host: config.host.clone(),
        port: config.port,
        insecure: config.insecure,
        approved,
        _usb: usb.clone(),
    };
    let mut h = tokio::time::timeout(Duration::from_secs(12), async {
        match (via, usb.as_ref()) {
            (Some(gateway), _) => {
                let hop = gateway
                    .channel_open_direct_tcpip(
                        config.host.as_str(),
                        config.port.into(),
                        "127.0.0.1",
                        0,
                    )
                    .await?;
                client::connect_stream(settings, hop.into_stream(), handler(approved)).await
            }
            (None, Some(lease)) => {
                // Retry a broken transport once on the same pinned iproxy.
                // Never replay key approvals, authentication or commands.
                let mut retry = approved.is_none() && lease.is_pinned();
                let mut decision = approved;
                loop {
                    let result = client::connect_stream(
                        settings.clone(),
                        lease.stream().await?,
                        handler(decision.take()),
                    )
                    .await;
                    match result {
                        Err(err) if usb_interrupted(&err) && retry => {
                            retry = false;
                            tokio::time::sleep(Duration::from_millis(400)).await;
                        }
                        Err(err) if usb_interrupted(&err) => {
                            break Err(err).context("USB 转发在 SSH 握手阶段断开，尚未验证密码");
                        }
                        other => break other,
                    }
                }
            }
            (None, None) => {
                client::connect(settings, (&config.host[..], config.port), handler(approved)).await
            }
        }
    })
    .await
    .context("Connection timed out after 12 seconds")?
    .context("SSH connection or host key verification failed")?;
    let user = config.username.as_str();
    let accepted = tokio::time::timeout(Duration::from_secs(15), async {
        match &config.auth_method {
            AuthMethod::Password { password } => password_auth(&mut h, user, password).await,
            AuthMethod::PublicKey { .. } => {
                let hash = h.best_supported_rsa_hash().await?.flatten();
                let private =
                    PrivateKeyWithHashAlg::new(Arc::new(key.context("missing private key")?), hash);
                Ok(h.authenticate_publickey(user, private).await?.success())
            }
            #[cfg(any(unix, windows))]
            AuthMethod::Agent => agent_auth(&mut h, user).await,
            #[cfg(not(any(unix, windows)))]
            AuthMethod::Agent => bail!("SSH agent unsupported"),
        }
    })
    .await
    .context("Authentication timed out")??;
    ensure!(accepted, "Authentication failed");
    Ok(h)
}

impl SshClient {
    pub async fn connect(&mut self, config: &SshConfig) -> Result<()> {
        let mut route = vec![config];
        while let Some(gateway) = route.last().and_then(|c| c.jump.as_deref()) {
            ensure!(route.len() <= 4, "more than four jumps");
            route.push(gateway);
        }
        let mut links = Vec::new();
        let mut owners = Vec::new();
        for step in route.into_iter().rev() {
            let usb = if let Some(mapping) = &step.usb {
                ensure!(
                    links.is_empty() && !step.insecure,
                    "USB 转发要求直接连接并校验 SSH 主机密钥"
                );
                let (owner, lease) = usb::Lease::open(step.port, mapping).await?;
                owners.push(owner);
                Some(lease)
            } else {
                None
            };
            let h = match dial(step, links.last(), None, usb.clone()).await {
                Ok(h) => h,
                Err(err) if err.is::<host_key::Change>() && host_key::interactive() => {
                    // No credential or shell command was sent to this endpoint.
                    let decision = host_key::Change::confirm(err).await?;
                    dial(step, links.last(), Some(decision), usb).await?
                }
                Err(err) => return Err(err),
            };
            links.push(h);
        }
        self.session = links.pop().map(Arc::new);
        self.gateways = links;
        self.usb_owners = owners;
        Ok(())
    }

    // This optional probe never treats arbitrary shell output as a command.
    // A restricted, subsystem-only SSH account stays on the native path.
    async fn has_bundle(&self, kind: &str) -> bool {
        let command =
            format!(r#"test -f "$HOME/.conch-services-v2/{kind}/server" && printf bundled"#);
        self.execute_command_timeout(&command, Duration::from_secs(5))
            .await
            .is_ok_and(|s| s == "bundled")
    }

    /// The ordinary file browser and the raw POSIX replacement extension must
    /// use the same server, including on SSH hosts without a subsystem.
    pub(super) async fn sftp_channel(
        &self,
        allow_bundle: bool,
    ) -> Result<Option<Channel<client::Msg>>> {
        let session = self.session.as_ref().context("Not connected")?;
        let bundled = allow_bundle && self.has_bundle("sftp").await;
        tokio::time::timeout(Duration::from_secs(12), async {
            let mut channel = session.channel_open_session().await?;
            if bundled {
                channel
                    .exec(true, crate::services::launch("sftp").into_bytes())
                    .await?;
            } else {
                channel.request_subsystem(true, "sftp").await?;
                loop {
                    match channel.wait().await {
                        Some(ChannelMsg::Success) => break,
                        Some(ChannelMsg::Failure) => {
                            let _ = channel.close().await;
                            return Ok(None);
                        }
                        Some(ChannelMsg::WindowAdjusted { .. }) => continue,
                        _ => bail!("SFTP 子系统未正常应答"),
                    }
                }
            }
            Ok(Some(channel))
        })
        .await
        .context("SFTP 通道打开超时")?
    }

    pub(crate) async fn negotiate_sftp(&self, allow_bundle: bool) -> Result<Option<SftpSession>> {
        let Some(channel) = self.sftp_channel(allow_bundle).await? else {
            return Ok(None);
        };
        let s = tokio::time::timeout(
            Duration::from_secs(12),
            SftpSession::new(channel.into_stream()),
        )
        .await
        .context("SFTP 握手超时")?
        .context("无法建立 SFTP，请检查服务端组件")?;
        Ok(Some(s))
    }

    /// Binary exec stream: bootstraps even when the remote SSH daemon has no SFTP.
    /// No executable permission or activation until the receiver has the full file.
    pub(crate) async fn send_server(&self, bytes: &'static [u8], sha: &str) -> Result<()> {
        let session = self.session.as_ref().context("Not connected")?;
        let name = format!(".conch-upload-{}", uuid::Uuid::new_v4());
        let cmd = format!(r#"umask 077; set -C; cat > "$HOME/{name}""#);
        let cleanup = format!(r#"rm -f "$HOME/{name}""#);
        let sent = tokio::time::timeout(Duration::from_secs(180), async {
            let mut channel = session.channel_open_session().await?;
            channel.exec(true, cmd.into_bytes()).await?;
            for chunk in bytes.chunks(32768) {
                channel.data(chunk).await?;
            }
            channel.eof().await?;
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::ExitStatus { exit_status: 0 } => return Ok::<_, anyhow::Error>(()),
                    ChannelMsg::Failure | ChannelMsg::ExitStatus { .. } | ChannelMsg::Close => {
                        break;
                    }
                    _ => {}
                }
            }
            bail!("服务端文件传输未完成，请检查主目录空间及权限")
        })
        .await
        .context("SSH 上传超时")
        .and_then(|v| v);
        let result = async {
            sent?;
            let stage = format!(r#""$HOME/{name}""#);
            let actual = self
                .execute_command(&format!("sha256sum < {stage}"))
                .await?;
            ensure!(
                actual.split_whitespace().next() == Some(sha),
                "上传校验失败，未激活"
            );
            let activate = format!("chmod 700 {stage} && {stage} --install {sha}");
            self.execute_command(&activate)
                .await
                .context("无法运行内置程序，请检查目录执行权限和已有版本")?;
            Ok(())
        }
        .await;
        let removed = self
            .execute_command_timeout(&cleanup, Duration::from_secs(10))
            .await;
        result?;
        removed.context("部署完成但临时文件未清理，请重新检测")?;
        Ok(())
    }

    pub(crate) async fn ftp_process(&self) -> Result<Channel<client::Msg>> {
        let channel = self
            .session
            .as_ref()
            .context("Not connected")?
            .channel_open_session()
            .await?;
        channel
            .exec(true, crate::services::launch("ftp").into_bytes())
            .await?;
        Ok(channel)
    }

    pub async fn direct(
        &self,
        host: &str,
        port: u16,
    ) -> Result<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + use<>> {
        let channel = self
            .session
            .as_ref()
            .context("Not connected")?
            .channel_open_direct_tcpip(host, port.into(), "127.0.0.1", 0)
            .await?;
        Ok(channel.into_stream())
    }

    pub async fn execute_command(&self, cmd: &str) -> Result<String> {
        self.execute_command_timeout(cmd, Duration::from_secs(45))
            .await
    }

    pub async fn execute_command_timeout(&self, cmd: &str, timeout: Duration) -> Result<String> {
        self.execute_result(cmd, timeout, None).await?.checked()
    }

    pub async fn execute_result(
        &self,
        cmd: &str,
        timeout: Duration,
        prompt: Option<(&str, &str)>,
    ) -> Result<CommandResult> {
        let session = self.session.as_ref().context("Not connected")?;
        let mut channel = tokio::time::timeout(timeout, session.channel_open_session())
            .await
            .context("channel open timed out")??;
        let mut data = Capture::default();
        let mut eof = false;
        let run = async {
            channel.exec(true, cmd.as_bytes()).await?;
            let mut challenge = prompt;
            let mut pending = Vec::new();
            if challenge.is_none() {
                channel.eof().await?;
            }
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { data: bytes } => data.push(false, &bytes),
                    ChannelMsg::ExtendedData { data: bytes, .. } => {
                        if let Some((prefix, secret)) = challenge {
                            pending.extend_from_slice(&bytes);
                            if let Some(pos) = pending
                                .windows(prefix.len())
                                .position(|part| part == prefix.as_bytes())
                            {
                                data.push(true, &pending[..pos]);
                                data.push(true, &pending[pos + prefix.len()..]);
                                pending.clear();
                                challenge = None;
                                ensure!(!secret.contains(['\n', '\r']), "invalid password format");
                                let input = zeroize::Zeroizing::new(format!("{secret}\n"));
                                channel.data(input.as_bytes()).await?;
                                channel.eof().await?;
                            } else if pending.len() > prefix.len() {
                                let n = pending.len() - prefix.len();
                                data.push(true, &pending[..n]);
                                pending.drain(..n);
                            }
                        } else {
                            data.push(true, &bytes)
                        }
                    }
                    ChannelMsg::ExitStatus { exit_status } => data.exit = Some(exit_status),
                    ChannelMsg::ExitSignal { signal_name, .. } => {
                        data.signal = Some(format!("{signal_name:?}"))
                    }
                    ChannelMsg::Eof => eof = true,
                    ChannelMsg::Failure => bail!("SSH exec request rejected"),
                    ChannelMsg::Close => break,
                    _ => {}
                }
                if eof && (data.exit.is_some() || data.signal.is_some()) {
                    break;
                }
            }
            data.push(true, &pending);
            Ok::<(), anyhow::Error>(())
        };
        let reason = match tokio::time::timeout(timeout, run).await {
            Err(_) => Some(format!(
                "Remote command timed out after {} seconds",
                timeout.as_secs()
            )),
            Ok(Err(e)) => Some(e.to_string()),
            Ok(Ok(())) => None,
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), channel.close()).await;
        Ok(data.finish(reason))
    }
}

impl SshClient {
    /// Git packet streams are binary: no UTF-8 conversion, output cap, PTY or shell profile.
    pub(crate) async fn git_stream(&self, verb: &str, path: &str) -> Result<()> {
        use std::io::Read;
        let session = self.session.as_ref().context("Not connected")?;
        let channel = session.channel_open_session().await?;
        let repo = crate::ios_ssh::shell_single_quote(path);
        // Keep the native command intact on hosts using git-shell/forced commands.
        let bundled = self.has_bundle("git").await;
        let cmd = if bundled {
            let operation = match verb {
                "git-upload-pack" => "upload-pack",
                "git-receive-pack" => "receive-pack",
                _ => bail!("unknown Git action"),
            };
            format!("{} {operation} {repo}", crate::services::launch("git"))
        } else {
            format!("{verb} {repo}")
        };
        channel.exec(true, cmd.into_bytes()).await?;
        let (mut rx, tx) = channel.split();
        let (pipe, mut bytes) = tokio::sync::mpsc::channel::<Vec<u8>>(8);
        // A blocked stdin read must not keep the async runtime alive after remote EOF.
        std::thread::spawn(move || {
            let mut input = std::io::stdin().lock();
            let mut buffer = [0u8; 32768];
            while let Ok(n) = input.read(&mut buffer) {
                if n == 0 || pipe.blocking_send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut sender = tokio::spawn(async move {
            while let Some(chunk) = bytes.recv().await {
                tx.data_bytes(chunk).await?;
            }
            tx.eof().await
        });
        let mut out = tokio::io::stdout();
        let mut err = tokio::io::stderr();
        let mut status = None;
        let mut eof = false;
        let mut sent = false;
        loop {
            tokio::select! {
                r=&mut sender,if !sent=>{r??;sent=true;}
                event=rx.wait()=>match event{
                    Some(ChannelMsg::Data{data})=>{out.write_all(&data).await?;out.flush().await?;}
                    Some(ChannelMsg::ExtendedData{data,..})=>{err.write_all(&data).await?;err.flush().await?;}
                    Some(ChannelMsg::ExitStatus{exit_status})=>status=Some(exit_status),
                    Some(ChannelMsg::Eof)=>eof=true,
                    Some(ChannelMsg::Failure|ChannelMsg::ExitSignal{..}|ChannelMsg::Close)|None=>break,
                    _=>{}
                }
            }
            if status.is_some() && eof {
                break;
            }
        }
        sender.abort();
        ensure!(status == Some(0), "远端 Git 服务未正常完成");
        Ok(())
    }
}

// No network or host credential store: the child sees only a disposable known_hosts.
#[cfg(all(test, unix))]
#[test]
fn changed_host_key_is_identified_without_replacing_it() {
    const ENV: &str = "CONCH_TEST_HOST_KEY_HOME";
    if let Some(dir) = std::env::var_os(ENV) {
        let dir = std::path::PathBuf::from(dir);
        assert_eq!(std::env::home_dir().as_ref(), Some(&dir));
        let name = "test.invalid";
        std::fs::create_dir(dir.join(".ssh")).unwrap();
        let file = dir.join(".ssh/known_hosts");
        let first = PrivateKey::random(&mut rand10::rng(), keys::Algorithm::Ed25519).unwrap();
        let second = PrivateKey::random(&mut rand10::rng(), keys::Algorithm::Ed25519).unwrap();
        let original = format!("{} {}\n", name, first.public_key().to_openssh().unwrap());
        std::fs::write(&file, &original).unwrap();
        let mut handler = Client {
            host: name.into(),
            port: 22,
            insecure: false,
            approved: None,
            _usb: None,
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        use client::Handler;
        assert!(
            rt.block_on(handler.check_server_key(&first.public_key().clone().into()))
                .unwrap()
        );
        let err = rt
            .block_on(handler.check_server_key(&second.public_key().clone().into()))
            .unwrap_err()
            .to_string();
        assert!(err.contains("host key changed") && err.contains("SHA256:"));
        assert_eq!(std::fs::read_to_string(file).unwrap(), original);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new(std::env::current_exe().unwrap())
            .env(ENV, dir.path())
            .env("HOME", dir.path())
            .args([
                "--exact",
                "ssh::transport::changed_host_key_is_identified_without_replacing_it"
            ])
            .status()
            .unwrap()
            .success()
    );
}
