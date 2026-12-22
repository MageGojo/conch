//! All device traffic stays in a child process with a disposable adb double.
#![cfg(unix)]
use r_shell_core::native_backend::session::{Sessions, Target};
use std::{
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

#[test]
fn reconnect_contract() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("adb-test");
    std::fs::write(
        &exe,
        r#"#!/bin/sh
set -eu
case "$1" in
  connect) echo dial >> "$FIXTURE/dials"; echo device > "$FIXTURE/state";;
  -s) case "$3" in
    get-state) cat "$FIXTURE/state";;
    *) echo unexpected >> "$FIXTURE/unexpected"; exit 1;;
  esac;;
  *) exit 1;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "mock_device", "--ignored", "--nocapture"])
        .env("CONCH_ADB", &exe)
        .env("FIXTURE", tmp.path())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        !tmp.path().join("unexpected").exists(),
        "connecting must not change device settings"
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("dials"))
            .unwrap()
            .lines()
            .count(),
        4
    );
}

#[tokio::test]
#[ignore = "invoked by reconnect_contract with a private adb process"]
async fn mock_device() {
    let Some(tmp) = std::env::var_os("FIXTURE") else {
        return;
    };
    let dir = std::path::PathBuf::from(tmp);
    assert_eq!(std::env::var_os("CONCH_ADB").unwrap(), dir.join("adb-test"));
    let sessions = Sessions::default();
    let t = || Target::Adb("fake:123".to_string());
    let (a, b) = tokio::join!(
        sessions.open("a", t(), false),
        sessions.open("a", t(), false)
    );
    assert_ne!(
        a.unwrap(),
        b.unwrap(),
        "one attempt shared by concurrent opens"
    );
    std::fs::write(dir.join("state"), "offline").unwrap();
    assert!(!sessions.open("a", t(), false).await.unwrap());
    let hits = AtomicUsize::new(0);
    sessions
        .run("a", true, |_| async {
            if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                anyhow::bail!("device offline")
            }
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    let writes = AtomicUsize::new(0);
    let failed: anyhow::Result<()> = sessions
        .run("a", false, |_| async {
            writes.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("Channel send error")
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(
        writes.load(Ordering::SeqCst),
        1,
        "never replay a write or command"
    );
    sessions
        .run("a", false, |_| async { Ok(()) })
        .await
        .unwrap();
    assert!(sessions.close("a").await);
    assert!(sessions.run("a", true, |_| async { Ok(()) }).await.is_err());
}

// An SSH peer on ephemeral loopback returning fixed responses, never a shell.
// Force the peer to close the stream between two successful reads.
struct Peer(usize);

impl russh::server::Handler for Peer {
    type Error = anyhow::Error;
    async fn auth_password(&mut self, _: &str, _: &str) -> anyhow::Result<russh::server::Auth> {
        Ok(russh::server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        _: russh::Channel<russh::server::Msg>,
        reply: russh::server::ChannelOpenHandle,
        _: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        reply.accept().await;
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: russh::ChannelId,
        _: &str,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        s: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        assert_eq!((cols, rows), (80, 24));
        s.channel_success(id)?;
        Ok(())
    }
    async fn shell_request(
        &mut self,
        id: russh::ChannelId,
        s: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        s.channel_success(id)?;
        s.data(id, b"ready".to_vec())?;
        Ok(())
    }
    async fn data(
        &mut self,
        id: russh::ChannelId,
        bytes: &[u8],
        s: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        if bytes == b"typed" {
            s.data(id, b"received".to_vec())?;
        }
        Ok(())
    }
    async fn window_change_request(
        &mut self,
        id: russh::ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        s: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        s.data(id, format!("{cols}x{rows}").into_bytes())?;
        Ok(())
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: russh::Channel<russh::server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: russh::server::ChannelOpenHandle,
        _: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        assert_eq!((host, port), ("fixture.invalid", 1234));
        reply.accept().await;
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream = channel.into_stream();
            let mut buf = [0; 4];
            if stream.read_exact(&mut buf).await.is_ok() && &buf == b"ping" {
                let _ = stream.write_all(b"pong").await;
                let _ = stream.shutdown().await;
            }
        });
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: russh::ChannelId,
        request: &[u8],
        session: &mut russh::server::Session,
    ) -> anyhow::Result<()> {
        session.channel_success(id)?;
        if request == b"split" {
            let bytes = "中文".as_bytes();
            session.data(id, bytes[..1].to_vec())?;
            session.data(id, bytes[1..].to_vec())?;
            session.extended_data(id, 1, b"diagnostic".to_vec())?;
            session.exit_status_request(id, 7)?;
        } else {
            session.data(id, format!("Darwin {}", self.0).into_bytes())?;
            if request != b"unknown" {
                session.exit_status_request(id, 0)?;
            }
        }
        session.eof(id)?;
        session.close(id)?;
        Ok(())
    }
}

#[tokio::test]
async fn forwarded_ssh_recovers_after_peer_loss() -> anyhow::Result<()> {
    use r_shell_core::native_backend::{AuthMethod, SshConfig};
    use std::{sync::Arc, time::Duration};
    use tokio::{net::TcpListener, time::timeout};
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let config = Arc::new(russh::server::Config {
        keys: vec![
            russh::keys::PrivateKey::random(&mut rand10::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap(),
        ],
        ..Default::default()
    });
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    let server = tokio::spawn(async move {
        for i in 1..=2 {
            let (socket, _) = listener.accept().await.unwrap();
            let session = russh::server::run_stream(config.clone(), socket, Peer(i))
                .await
                .unwrap();
            tx.send(session.handle()).await.unwrap();
            tokio::spawn(session);
        }
    });
    let sessions = Sessions::default();
    let target = Target::Ssh(
        SshConfig {
            host: "127.0.0.1".into(),
            port,
            username: "fixture".into(),
            auth_method: AuthMethod::Password {
                password: String::new(),
            },
            jump: None,
            insecure: true,
            usb: None,
        },
        Default::default(),
    );
    timeout(Duration::from_secs(12), async {
        assert!(!sessions.open("phone", target.clone(), false).await?);
        assert!(sessions.open("phone", target, false).await?);
        let original = sessions
            .run("phone", true, |m| async move { Ok(m) })
            .await?;
        assert_eq!(
            original.execute_command_raw("phone", "probe").await?,
            "Darwin 1"
        );
        {
            let pty = original.lease_pty("phone", 80, 24).await?;
            let mut stream = pty.output_rx.lock().await;
            assert_eq!(stream.recv().await.as_deref(), Some(b"ready".as_slice()));
            pty.input_tx.send(b"typed".to_vec()).await?;
            assert_eq!(stream.recv().await.as_deref(), Some(b"received".as_slice()));
            pty.resize_tx.send((91, 27)).await?;
            assert_eq!(stream.recv().await.as_deref(), Some(b"91x27".as_slice()));
            pty.cancel.cancel();
            assert!(stream.recv().await.is_none());
        }
        let result = original.execute_result("phone", "split").await?;
        assert_eq!(result.exit_code, Some(7));
        assert_eq!(result.stdout, "中文");
        assert_eq!(result.stderr, "diagnostic");
        assert!(!original.execute_result("phone", "unknown").await?.completed);
        {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let forward = original
                .forward("phone", 0, "fixture.invalid", 1234)
                .await?;
            let port = forward.port;
            let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
            client.write_all(b"ping").await?;
            let mut answer = [0; 4];
            client.read_exact(&mut answer).await?;
            assert_eq!(&answer, b"pong");
            forward.stop().await;
            assert!(
                tokio::net::TcpStream::connect(("127.0.0.1", port))
                    .await
                    .is_err()
            );
        }
        rx.recv()
            .await
            .unwrap()
            .disconnect(russh::Disconnect::ByApplication, "drop".into(), "en".into())
            .await?;
        // No timing guess: wait for the transport to observe EOF.
        while original.execute_command_raw("phone", "probe").await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let next = sessions
            .run("phone", true, |m| async move {
                m.execute_command_raw("phone", "probe").await
            })
            .await?;
        assert_eq!(next, "Darwin 2");
        assert!(sessions.close("phone").await);
        server.await?;
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    Ok(())
}

#[test]
fn usb_password_and_key_rotation() -> anyhow::Result<()> {
    use std::{env, fs};
    const VAR: &str = "CONCH_USB_FIXTURE";
    let Some(path) = env::var_os(VAR) else {
        let tmp = tempfile::tempdir()?;
        let bin = tmp.path();
        let fake = bin.join("iproxy");
        // A test double only accepts one fixture device and a loopback test peer.
        fs::write(
            &fake,
            r#"#!/usr/bin/env python3
import asyncio,os,sys
assert sys.argv[1:6]==['-l','-s','127.0.0.1','-u','fixture-0001']
local,remote=map(int,sys.argv[6].split(':'))
async def pipe(src,dst):
    try:
        while data:=await src.read(32768):
            dst.write(data)
            await dst.drain()
    finally:dst.close()
async def relay(r,w):
    a,b=await asyncio.open_connection('127.0.0.1',remote)
    await asyncio.gather(pipe(r,b),pipe(a,w),return_exceptions=True)
async def serve():
    s=await asyncio.start_server(relay,'127.0.0.1',local)
    with open(os.path.join(os.environ['HOME'],'starts'),'a') as f:f.write('ready\n')
    async with s:await s.serve_forever()
asyncio.run(serve())
"#,
        )?;
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700))?;
        let list = bin.join("idevice_id");
        fs::write(&list, "#!/bin/sh\necho fixture-0001\n")?;
        fs::set_permissions(&list, fs::Permissions::from_mode(0o700))?;
        let path = env::join_paths(
            std::iter::once(bin.to_path_buf())
                .chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )?;
        let status = Command::new(env::current_exe()?)
            .args(["--exact", "usb_password_and_key_rotation", "--nocapture"])
            .env(VAR, bin)
            .env("HOME", bin)
            .env("PATH", path)
            .status()?;
        assert!(status.success());
        return Ok(());
    };
    let dir = std::path::PathBuf::from(path);
    assert_eq!(std::env::home_dir(), Some(dir.clone()));
    assert_eq!(
        env::split_paths(&env::var_os("PATH").unwrap()).next(),
        Some(dir.clone())
    );
    assert!(dir.join("iproxy").is_file() && dir.join("idevice_id").is_file());
    fs::create_dir(dir.join(".ssh"))?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(24), usb_contract(&dir)).await?
        })
}

async fn usb_contract(dir: &std::path::Path) -> anyhow::Result<()> {
    use r_shell_core::{
        connections,
        ssh::{SshClient, host_key},
    };
    use russh::keys::{Algorithm, HashAlg, PrivateKey};
    use std::{fs, sync::Arc};
    use tokio::net::TcpListener;
    struct Login(Arc<AtomicUsize>);
    impl russh::server::Handler for Login {
        type Error = anyhow::Error;
        async fn auth_password(
            &mut self,
            user: &str,
            value: &str,
        ) -> anyhow::Result<russh::server::Auth> {
            self.0.fetch_add(1, Ordering::SeqCst);
            assert!(user == "fixture" && value == "demo-only");
            Ok(russh::server::Auth::Accept)
        }
    }
    let listen = TcpListener::bind(("127.0.0.1", 0)).await?;
    let remote = listen.local_addr()?.port();
    let local = TcpListener::bind(("127.0.0.1", 0))
        .await?
        .local_addr()?
        .port();
    let old = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
    let fresh = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
    let fp = fresh.public_key().fingerprint(HashAlg::Sha256).to_string();
    let path = dir.join(".ssh/known_hosts");
    let prefix = format!(
        "# preserved\nalias.invalid {}",
        old.public_key().to_openssh()?
    );
    let original = format!(
        "{prefix}\n[127.0.0.1]:{local} {}\n",
        old.public_key().to_openssh()?
    );
    fs::write(&path, &original)?;
    let count = Arc::new(AtomicUsize::new(0));
    let log = count.clone();
    let server = tokio::spawn(async move {
        let config = Arc::new(russh::server::Config {
            keys: vec![fresh],
            ..Default::default()
        });
        while let Ok((socket, _)) = listen.accept().await {
            if let Ok(session) =
                russh::server::run_stream(config.clone(), socket, Login(log.clone())).await
            {
                tokio::spawn(session);
            }
        }
    });
    let saved = serde_json::from_value(
        serde_json::json!({"id":"test","name":"demo","username":"fixture","protocol":"SSH",
        "host":"127.0.0.1","port":local,"tags":["platform:ios"],"auth_method":"password","password":"demo-only",
        "description":format!("iproxy {local}→{remote} (USB)") }),
    )?;
    let cfg = connections::build_ssh_config(&saved, false)?;
    assert!(cfg.usb.is_some());
    let listening = || std::net::TcpListener::bind(("127.0.0.1", local)).is_err();
    let mut ssh = SshClient::new();
    for allow in [false, true] {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let connect = host_key::with_review(tx, ssh.connect(&cfg));
        let review = async {
            let Some(question) = rx.recv().await else {
                return false;
            };
            assert!(question.detail.contains(&fp) && question.detail.contains(&local.to_string()));
            assert_eq!(count.load(Ordering::SeqCst), 0);
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            question.answer.send(allow).is_ok()
        };
        let (result, shown) = tokio::join!(connect, review);
        assert!(shown, "no review: {result:?}");
        if allow {
            result?;
        } else {
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(&path)?, original);
            assert!(!listening());
        }
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(fs::read_to_string(&path)?.starts_with(&prefix));
    assert!(listening());
    let mut other = SshClient::new();
    other.connect(&cfg).await?;
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(fs::read_to_string(dir.join("starts"))?.lines().count(), 2);
    ssh.disconnect().await?;
    assert!(listening());
    other.disconnect().await?;
    assert!(!listening());
    let foreign = TcpListener::bind(("127.0.0.1", local)).await?;
    assert!(ssh.connect(&cfg).await.is_err());
    assert_eq!(foreign.local_addr()?.port(), local);
    server.abort();
    Ok(())
}
