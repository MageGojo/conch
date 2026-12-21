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
