//! Bounded SFTP copy. Incomplete bytes never replace the destination.
use super::{SftpSession, SshClient};
use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, Packet, StatusCode},
};
use std::{io::SeekFrom, path::Path};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const PREVIEW_MAX: u64 = 4 * 1024 * 1024;
const BUFFER: usize = 64 * 1024;

#[derive(Default, Clone)]
pub struct Transfer {
    pub cancel: CancellationToken,
    pub resume: bool,
}

fn partial(target: &str, resume: bool) -> String {
    if resume {
        format!("{target}.conch-part")
    } else {
        format!("{target}.{}.conch-part", Uuid::new_v4())
    }
}

async fn prefix(
    mut src: impl AsyncRead + Unpin,
    mut dst: impl AsyncRead + Unpin,
    mut size: u64,
) -> Result<()> {
    let mut a = vec![0; BUFFER];
    let mut b = vec![0; BUFFER];
    while size > 0 {
        let n = size.min(BUFFER as u64) as usize;
        src.read_exact(&mut a[..n]).await?;
        dst.read_exact(&mut b[..n]).await?;
        ensure!(
            a[..n] == b[..n],
            "断点与源文件内容不同，未改动目标；请关闭续传后重试"
        );
        size -= n as u64;
    }
    Ok(())
}

async fn pump(
    mut src: impl AsyncRead + Unpin,
    mut dst: impl AsyncWrite + Unpin,
    mut offset: u64,
    total: Option<u64>,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64> {
    let mut buf = vec![0; BUFFER];
    progress(offset, total.unwrap_or(0));
    loop {
        let n = src.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).await?;
        offset += n as u64;
        progress(offset, total.unwrap_or(0));
    }
    dst.flush().await?;
    ensure!(
        total.is_none_or(|size| size == offset),
        "source changed during transfer"
    );
    Ok(offset)
}

async fn attributes(s: &SftpSession, path: &str) -> Result<Option<FileAttributes>> {
    match s.symlink_metadata(path).await {
        Ok(v) => {
            ensure!(
                !v.file_type().is_symlink() && !v.file_type().is_dir(),
                "refusing to replace a directory or symlink"
            );
            Ok(Some(v))
        }
        Err(Error::Status(st)) if st.status_code == StatusCode::NoSuchFile => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl SshClient {
    pub(crate) async fn create_folder(&self, path: &str) -> Result<()> {
        let s = self.open_sftp().await?;
        s.create_dir(path).await?;
        let _ = s.close().await;
        Ok(())
    }

    async fn replace_remote(
        &self,
        s: &SftpSession,
        staged: &str,
        target: &str,
        exists: bool,
    ) -> Result<()> {
        if !exists {
            return Ok(s.rename(staged, target).await?);
        }
        // OpenSSH's extension implements POSIX atomic replacement; never unlink first.
        let channel = self.sftp_channel(true).await?.context("SFTP 未启用")?;
        let raw = RawSftpSession::new(channel.into_stream());
        let version = raw.init().await?;
        let extension = "posix-rename@openssh.com";
        if version.extensions.contains_key(extension) {
            let mut bytes = Vec::new();
            for path in [staged, target] {
                bytes.extend_from_slice(&u32::try_from(path.len())?.to_be_bytes());
                bytes.extend_from_slice(path.as_bytes());
            }
            let reply = raw.extended(extension, bytes).await?;
            let _ = raw.close_session();
            ensure!(
                matches!(reply,Packet::Status(st) if st.status_code==StatusCode::Ok),
                "atomic remote rename failed; check destination before retrying"
            );
            Ok(())
        } else {
            let _ = raw.close_session();
            // Servers implementing only SFTP v3 may reject replacement. Preserve the original.
            s.rename(staged, target)
                .await
                .context("server does not support replacing this path; choose a new destination")
        }
    }

    async fn send(
        &self,
        mut input: impl AsyncRead + Unpin + Send,
        total: u64,
        target: &str,
        opts: &Transfer,
        progress: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        let s = self.open_sftp().await?;
        let old = attributes(&s, target).await?;
        let temp = partial(target, opts.resume);
        let previous = if opts.resume {
            attributes(&s, &temp).await?
        } else {
            None
        };
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let mut out = if previous.is_some() {
            s.open_with_flags(&temp, OpenFlags::READ | OpenFlags::WRITE)
                .await?
        } else {
            s.open_with_flags_and_attributes(
                &temp,
                OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                attrs,
            )
            .await?
        };
        let transfer = async {
            let offset = previous.as_ref().and_then(|a| a.size).unwrap_or(0);
            ensure!(offset <= total, "invalid resume offset");
            if previous.is_some() {
                ensure!(
                    previous.as_ref().is_some_and(|p| p.size.is_some()),
                    "missing resume size"
                );
                prefix(&mut input, &mut out, offset).await?;
                out.seek(SeekFrom::Start(offset)).await?;
            }
            let completed = pump(input, &mut out, offset, Some(total), progress).await?;
            out.sync_all().await?;
            if let Some(mode) = old.as_ref().and_then(|m| m.permissions) {
                let mut attrs = FileAttributes::empty();
                attrs.permissions = Some(mode & 0o777);
                out.set_metadata(attrs).await?;
            }
            out.shutdown().await?;
            Ok::<u64, anyhow::Error>(completed)
        };
        let result = tokio::select! {biased;_=opts.cancel.cancelled()=>Err(anyhow::anyhow!("transfer cancelled")),result=transfer=>result};
        drop(out);
        let result = match result {
            Ok(n) if !opts.cancel.is_cancelled() => self
                .replace_remote(&s, &temp, target, old.is_some())
                .await
                .map(|()| n),
            Ok(_) => Err(anyhow::anyhow!("transfer cancelled")),
            Err(e) => Err(e),
        };
        if result.is_err() && !opts.resume {
            let _ = s.remove_file(&temp).await;
        }
        let _ = s.close().await;
        result
    }

    pub async fn upload(
        &self,
        local: &str,
        remote: &str,
        opts: &Transfer,
        progress: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        let input = tokio::fs::File::open(local).await?;
        let meta = input.metadata().await?;
        ensure!(meta.is_file(), "expected a regular local file");
        self.send(input, meta.len(), remote, opts, progress).await
    }

    pub async fn download(
        &self,
        remote: &str,
        local: &str,
        opts: &Transfer,
        progress: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        let target = Path::new(local);
        ensure!(
            !target.is_symlink() && !target.is_dir(),
            "expected a local file path"
        );
        let s = self.open_sftp().await?;
        let mut input = s.open(remote).await?;
        let size = input.metadata().await?.size;
        let temp = partial(local, opts.resume);
        let path = Path::new(&temp);
        let exists = opts.resume && path.try_exists()?;
        ensure!(!path.is_symlink(), "invalid resume file");
        let mut open = std::fs::OpenOptions::new();
        open.read(true).write(true).create_new(!exists);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let f = open.open(path)?;
        f.try_lock().context("transfer already running")?;
        let meta = f.metadata()?;
        ensure!(meta.is_file(), "not a regular file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(meta.nlink() == 1, "refusing linked partial file");
        }
        let mut staging = tokio::fs::File::from_std(f);
        let transfer = async {
            let offset = meta.len();
            ensure!(size.is_none_or(|n| offset <= n), "invalid resume offset");
            prefix(&mut input, &mut staging, offset).await?;
            let n = pump(&mut input, &mut staging, offset, size, progress).await?;
            staging.sync_all().await?;
            Ok::<u64, anyhow::Error>(n)
        };
        let result = tokio::select! {biased;_=opts.cancel.cancelled()=>Err(anyhow::anyhow!("transfer cancelled")),result=transfer=>result};
        drop(staging);
        let result = match result {
            Ok(n) if !opts.cancel.is_cancelled() => tokio::fs::rename(path, target)
                .await
                .map(|()| n)
                .map_err(Into::into),
            Ok(_) => Err(anyhow::anyhow!("transfer cancelled")),
            Err(e) => Err(e),
        };
        if result.is_err() && !opts.resume {
            let _ = tokio::fs::remove_file(path).await;
        }
        let _ = s.close().await;
        result
    }

    pub async fn upload_file_from_bytes(&self, bytes: &[u8], remote: &str) -> Result<u64> {
        ensure!(
            bytes.len() as u64 <= PREVIEW_MAX,
            "content too large; use upload"
        );
        self.send(
            bytes,
            bytes.len() as u64,
            remote,
            &Transfer::default(),
            |_, _| {},
        )
        .await
    }
    pub async fn download_file_to_memory(&self, remote: &str) -> Result<Vec<u8>> {
        let s = self.open_sftp().await?;
        let mut reader = s.open(remote).await?.take(PREVIEW_MAX + 1);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        if bytes.len() as u64 > PREVIEW_MAX {
            bail!("preview exceeds 4 MiB; use download")
        }
        Ok(bytes)
    }
    pub async fn upload_file(&self, local: &str, remote: &str) -> Result<u64> {
        self.upload_file_progress(local, remote, |_, _| {}).await
    }
    pub async fn download_file(&self, remote: &str, local: &str) -> Result<u64> {
        self.download_file_progress(remote, local, |_, _| {}).await
    }
    pub async fn upload_file_progress(
        &self,
        local: &str,
        remote: &str,
        f: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        self.upload(local, remote, &Transfer::default(), f).await
    }
    pub async fn download_file_progress(
        &self,
        remote: &str,
        local: &str,
        f: impl FnMut(u64, u64) + Send,
    ) -> Result<u64> {
        self.download(remote, local, &Transfer::default(), f).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn resume_checks_all_prefix_bytes_and_final_size() -> Result<()> {
        let input = vec![7; BUFFER * 4 + 3];
        let mut src = input.as_slice();
        prefix(&mut src, &input[..BUFFER + 1], BUFFER as u64 + 1).await?;
        let mut out = input[..BUFFER + 1].to_vec();
        pump(
            src,
            &mut out,
            BUFFER as u64 + 1,
            Some(input.len() as u64),
            |_, _| {},
        )
        .await?;
        assert_eq!(out, input);
        assert!(prefix(&b"a"[..], &b"b"[..], 1).await.is_err());
        assert!(
            pump(&b"a"[..], tokio::io::sink(), 0, Some(2), |_, _| {})
                .await
                .is_err()
        );
        Ok(())
    }
}
