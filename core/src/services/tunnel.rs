//! Private foreground FTP. The SSH channel owns the remote process lifetime.
use super::Service;
use anyhow::{Context, Result, bail, ensure};
use russh::ChannelMsg;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::AsyncReadExt,
    net::TcpListener,
    task::{JoinHandle, JoinSet},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub struct FtpSession {
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
    removed: CancellationToken,
}
impl FtpSession {
    pub fn was_removed(&self) -> bool {
        self.removed.is_cancelled()
    }
    pub fn running(&self) -> bool {
        self.task.as_ref().is_some_and(|t| !t.is_finished())
    }
    pub async fn stop(mut self) {
        self.stop.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}
impl Drop for FtpSession {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Service<'_> {
    pub async fn start(&self, secret: &str) -> Result<FtpSession> {
        ensure!(
            self.kind == "ftp" && self.profile.protocol == "SSH",
            "请从 SSH 连接启动临时 FTP"
        );
        ensure!(
            (12..=128).contains(&secret.len()) && secret.bytes().all(|b| b.is_ascii_graphic()),
            "请单独设置 12–128 位可打印 ASCII 临时口令，不含空格"
        );
        let mut listeners = Vec::new();
        for port in 2121..=2125 {
            listeners.push((
                port,
                TcpListener::bind(("127.0.0.1", port))
                    .await
                    .with_context(|| format!("本机端口 {port} 被占用"))?,
            ));
        }
        let (ssh, config) = self.connect().await?;
        let report = self.inspect(&ssh, &config).await?;
        ensure!(report.state == "installed", "请先检测并安装临时 FTP 组件");
        let mut channel = timeout(Duration::from_secs(12), async {
            let mut channel = ssh.ftp_process().await?;
            let line = Zeroizing::new(format!("{secret}\n"));
            channel.data(line.as_bytes()).await?;
            let mut answer = Vec::new();
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data }) => {
                        answer.extend_from_slice(&data);
                        ensure!(b"CONCH_FTP_V2_READY\n".starts_with(&answer), "启动应答异常");
                        if answer.ends_with(b"\n") {
                            break;
                        }
                    }
                    None
                    | Some(
                        ChannelMsg::Failure
                        | ChannelMsg::Eof
                        | ChannelMsg::Close
                        | ChannelMsg::ExitStatus { .. },
                    ) => bail!("临时 FTP 启动失败，请检查远端口和用户权限"),
                    _ => {}
                }
            }
            let mut control = ssh
                .direct("127.0.0.1", 2121)
                .await
                .context("SSH 不允许本地转发")?;
            let mut banner = [0u8; 3];
            control.read_exact(&mut banner).await?;
            ensure!(banner == *b"220", "FTP 握手失败");
            Ok::<_, anyhow::Error>(channel)
        })
        .await
        .context("FTP 启动超时")??;

        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let removed = CancellationToken::new();
        let removal = removed.clone();
        let ssh = Arc::new(ssh);
        let task = tokio::spawn(async move {
            let mut workers = JoinSet::new();
            for (port, listener) in listeners {
                let ssh = ssh.clone();
                workers.spawn(async move{
                    let mut streams=JoinSet::new();
                    loop{
                        tokio::select!{
                            Some(_)=streams.join_next(),if !streams.is_empty()=>{},
                            next=listener.accept(),if streams.len()<12=>{
                                let Ok((mut socket,_))=next else{break};
                                let client=ssh.clone();
                                streams.spawn(async move {
                                    if let Ok(Ok(mut remote))=timeout(Duration::from_secs(12),client.direct("127.0.0.1",port)).await{
                                        let _=tokio::io::copy_bidirectional(&mut socket,&mut remote).await;
                                    }
                                });
                            }
                        }
                    }
                });
            }
            loop {
                tokio::select! {
                    _=cancel.cancelled()=>break,
                    _=workers.join_next()=>break,
                    msg=channel.wait()=>match msg{
                        None|Some(ChannelMsg::Eof|ChannelMsg::Close|ChannelMsg::ExitStatus{..}|ChannelMsg::ExitSignal{..})=>break,
                        Some(ChannelMsg::Data{data}) if &data[..]==b"CONCH_FTP_V2_REMOVED\n"=>removal.cancel(),
                        _=>{}
                    }
                }
            }
            workers.shutdown().await;
            let _ = timeout(Duration::from_secs(3), async {
                let _ = channel.eof().await;
                while let Some(msg) = channel.wait().await {
                    if matches!(msg, ChannelMsg::Close | ChannelMsg::ExitStatus { .. }) {
                        break;
                    }
                }
                let _ = channel.close().await;
            })
            .await;
        });
        Ok(FtpSession {
            stop,
            task: Some(task),
            removed,
        })
    }
}
