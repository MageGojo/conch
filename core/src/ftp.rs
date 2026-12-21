//! File-only passive FTP or explicit TLS. No shell, command execution or implicit downgrade.
use crate::{
    model::SavedConnection,
    native_backend::transfer::Direction,
    ssh::{
        SftpEntry,
        transfer::{PREVIEW_MAX, Transfer},
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::Path,
    time::{Duration, SystemTime},
};
use suppaftp::{
    list::ListParser,
    tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream},
    tokio_rustls::{TlsConnector, rustls},
    types::FileType,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};

fn safe(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty() && !value.contains(['\r', '\n', '\0']),
        "FTP 路径或登录参数无效"
    );
    Ok(())
}
pub struct Client {
    socket: AsyncRustlsFtpStream,
    home: String,
}
async fn copy(
    mut src: impl AsyncRead + Unpin,
    mut dst: impl AsyncWrite + Unpin,
    total: Option<u64>,
    ctrl: &Transfer,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64> {
    let mut buf = vec![0u8; 65536];
    let mut done = 0;
    progress(0, total.unwrap_or(0));
    loop {
        tokio::select! {
            biased;
            _=ctrl.cancel.cancelled()=>bail!("FTP 传输已取消"),
            result=timeout(Duration::from_secs(45),async{
                let count=src.read(&mut buf).await?;
                if count>0 {dst.write_all(&buf[..count]).await?;}
                Ok::<_,std::io::Error>(count)
            })=>{
                let count=result.context("FTP 数据传输超时")??;
                if count==0{break}
                done+=count as u64;progress(done,total.unwrap_or(0));
            }
        }
    }
    dst.flush().await?;
    ensure!(
        total.is_none_or(|n| n == done),
        "FTP 文件大小发生变化，未替换目标文件"
    );
    Ok(done)
}
impl Client {
    pub async fn connect(c: &SavedConnection) -> Result<Self> {
        ensure!(c.is_ftp(), "not a file connection");
        let password = c.password.as_deref().context("请先设置 FTP 口令")?;
        for val in [&c.username[..], &c.host[..], password] {
            safe(val)?;
        }
        timeout(Duration::from_secs(20), async {
            let mut socket = AsyncRustlsFtpStream::connect((c.host.as_str(), c.port))
                .await
                .context("无法连接 FTP 服务器")?;
            socket.set_passive_nat_workaround(true);
            if c.protocol == "FTPS" {
                let roots = rustls::RootCertStore::from_iter(
                    webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                );
                let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
                    rustls::crypto::aws_lc_rs::default_provider(),
                ))
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots)
                .with_no_client_auth();
                socket = socket
                    .into_secure(
                        AsyncRustlsConnector::from(TlsConnector::from(std::sync::Arc::new(config))),
                        &c.host,
                    )
                    .await
                    .map_err(|_| anyhow::anyhow!("FTPS TLS 握手或证书验证失败，未降级到明文"))?;
            }
            socket
                .login(c.username.as_str(), password)
                .await
                .map_err(|_| anyhow::anyhow!("FTP 登录失败，请核对用户名与口令"))?;
            socket.transfer_type(FileType::Binary).await?;
            let home = socket.pwd().await?;
            Ok(Self { socket, home })
        })
        .await
        .context("FTP 连接超时")?
    }
    pub async fn alive(&mut self) -> bool {
        matches!(
            timeout(Duration::from_secs(4), self.socket.noop()).await,
            Ok(Ok(()))
        )
    }
    pub async fn quit(&mut self) {
        let _ = timeout(Duration::from_secs(2), self.socket.quit()).await;
    }
    pub async fn list(&mut self, path: &str) -> Result<(String, Vec<SftpEntry>)> {
        let requested = if path.is_empty() || path == "." {
            &self.home
        } else {
            path
        };
        safe(requested)?;
        self.socket.cwd(requested).await?;
        let root = self.socket.pwd().await?;
        let (lines, mlsd) = match self.socket.mlsd(None).await {
            Ok(lines) => (lines, true),
            Err(_) => (self.socket.list(None).await?, false),
        };
        let mut entries = vec![];
        for line in lines {
            let parsed = if mlsd {
                ListParser::parse_mlsd(&line)
            } else {
                ListParser::parse_posix(&line).or_else(|_| ListParser::parse_dos(&line))
            };
            let Ok(file) = parsed else { continue };
            let name = file.name();
            if matches!(name, "" | "." | "..") || name.contains(['/', '\n', '\r', '\0']) {
                continue;
            }
            entries.push(SftpEntry {
                name: name.into(),
                is_dir: file.is_directory(),
                is_symlink: file.is_symlink(),
                size: file.size() as u64,
                permissions: if file.is_directory() { "DIR" } else { "FILE" }.into(),
                owner: None,
                modified_unix: file
                    .modified()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64,
            });
        }
        entries.sort_by_key(|f| (!f.is_dir, f.name.to_lowercase()));
        Ok((root, entries))
    }
    pub async fn create_folder(&mut self, path: &str) -> Result<()> {
        safe(path)?;
        self.socket.mkdir(path).await?;
        Ok(())
    }
    pub async fn rename(&mut self, path: &str, to: &str) -> Result<()> {
        safe(path)?;
        safe(to)?;
        self.socket.rename(path, to).await?;
        Ok(())
    }
    pub async fn delete(&mut self, path: &str, is_dir: bool) -> Result<()> {
        safe(path)?;
        ensure!(
            !matches!(
                path.trim_end_matches('/').rsplit('/').next(),
                None | Some("" | "." | "..")
            ),
            "无效删除目标"
        );
        if is_dir {
            self.socket.rmdir(path).await?;
        } else {
            self.socket.rm(path).await?;
        }
        Ok(())
    }
    pub async fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        safe(path)?;
        let mut stream = self.socket.retr_as_stream(path).await?;
        let mut out = vec![];
        (&mut stream)
            .take(PREVIEW_MAX + 1)
            .read_to_end(&mut out)
            .await?;
        ensure!((out.len() as u64) <= PREVIEW_MAX, "预览上限 4 MiB，请下载");
        stream.finish().await?;
        Ok(out)
    }
    async fn send(
        &mut self,
        src: impl AsyncRead + Unpin,
        size: u64,
        path: &str,
        ctrl: &Transfer,
        progress: impl FnMut(u64, u64),
    ) -> Result<u64> {
        safe(path)?;
        let part = format!("{path}.{}.conch-part", uuid::Uuid::new_v4());
        let result = async {
            let mut writer = self.socket.put_with_stream(&part).await?;
            let done = copy(src, &mut writer, Some(size), ctrl, progress).await?;
            writer.finish().await?;
            ensure!(!ctrl.cancel.is_cancelled(), "FTP 传输已取消");
            self.socket
                .rename(part.as_str(), path)
                .await
                .context("FTP 服务器拒绝重命名，原目标未主动删除")?;
            Ok::<u64, anyhow::Error>(done)
        }
        .await;
        if result.is_err() {
            let _ = timeout(Duration::from_secs(3), self.socket.rm(&part)).await;
        }
        result
    }
    pub async fn write(&mut self, path: &str, data: &[u8]) -> Result<u64> {
        ensure!(data.len() as u64 <= PREVIEW_MAX, "请使用上传功能");
        self.send(
            data,
            data.len() as u64,
            path,
            &Transfer::default(),
            |_, _| {},
        )
        .await
    }
    pub async fn transfer(
        &mut self,
        dir: Direction,
        local: &str,
        remote: &str,
        ctrl: &Transfer,
        progress: impl FnMut(u64, u64),
    ) -> Result<u64> {
        safe(remote)?;
        ensure!(!ctrl.resume, "FTP 暂不支持断点续传");
        let path = Path::new(local);
        match dir {
            Direction::Upload => {
                let input = tokio::fs::File::open(path).await?;
                let meta = input.metadata().await?;
                ensure!(meta.is_file(), "请指定本机文件");
                self.send(input, meta.len(), remote, ctrl, progress).await
            }
            Direction::Download => {
                ensure!(!path.is_symlink() && !path.is_dir(), "请选择本机文件路径");
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let file = tempfile::NamedTempFile::new_in(parent)?;
                let mut output = tokio::fs::File::from_std(file.reopen()?);
                let total = self.socket.size(remote).await.ok().map(|v| v as u64);
                let mut stream = self.socket.retr_as_stream(remote).await?;
                let n = copy(&mut stream, &mut output, total, ctrl, progress).await?;
                stream.finish().await?;
                output.sync_all().await?;
                drop(output);
                ensure!(!ctrl.cancel.is_cancelled(), "FTP 传输已取消");
                file.persist(path)?;
                Ok(n)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn copies_binary_with_progress_and_honours_cancel() -> Result<()> {
        let source = vec![0x9a; 160023];
        let mut result = Vec::new();
        let mut last = (0, 0);
        copy(
            source.as_slice(),
            &mut result,
            Some(source.len() as u64),
            &Transfer::default(),
            |n, total| last = (n, total),
        )
        .await?;
        assert_eq!(result, source);
        assert_eq!(last, (160023, 160023));
        let ctrl = Transfer::default();
        ctrl.cancel.cancel();
        assert!(
            copy(source.as_slice(), tokio::io::sink(), None, &ctrl, |_, _| {})
                .await
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn ftp_never_reuses_an_ssh_secret_or_accepts_control_lines() {
        use crate::connections::{ConnectionPatch, NewConnection, apply_patch, build_connection};
        let mut c = build_connection(NewConnection {
            name: "fixture".into(),
            host: "localhost".into(),
            username: "test".into(),
            port: 22,
            password: Some("fixture".into()),
            ..Default::default()
        })
        .unwrap();
        assert!(
            apply_patch(
                &mut c,
                ConnectionPatch {
                    protocol: Some("ftp".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(c.protocol, "SSH");
        for invalid in ["", "wrong\nfile", "bad\r", "broken\0"] {
            assert!(safe(invalid).is_err());
        }
    }
}
