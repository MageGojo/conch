use anyhow::Result;
use russh::keys::{PrivateKey, decode_secret_key};
use russh::*;
pub mod host_key;
pub mod transfer;
mod transport;
pub mod usb;
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::pty::PtySession;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    #[serde(default)]
    pub jump: Option<Box<SshConfig>>,
    /// When true, skip host-key verification entirely (dangerous; opt-in via
    /// `--insecure`). When false (default), host keys are verified against
    /// `~/.ssh/known_hosts` with trust-on-first-use.
    #[serde(default)]
    pub insecure: bool,
    /// Derived from an explicitly saved local USB profile, not wire input.
    #[serde(skip)]
    pub usb: Option<usb::Mapping>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type")]
pub enum AuthMethod {
    Agent,
    Password {
        password: String,
    },
    PublicKey {
        key_path: String,
        passphrase: Option<String>,
    },
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize)]
pub struct SshSession {
    pub id: String,
    pub config: SshConfig,
    pub connected: bool,
}

/// One entry from an SFTP directory listing.
///
/// Unlike the legacy `ls -la` parser ([`crate::native_backend::RemoteFileEntry`]),
/// this carries structured metadata straight from the SFTP protocol, so it works
/// on non-Linux hosts (e.g. Windows OpenSSH) and needs no text parsing.
#[derive(Debug, Clone)]
pub struct SftpEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    /// File size in bytes (0 for directories / unknown).
    pub size: u64,
    /// Unix-style permission string, e.g. `rwxr-xr-x` (empty if unknown).
    pub permissions: String,
    /// Last-modified time as Unix seconds (0 if the server omitted it).
    pub modified_unix: i64,
    /// Display only. Some file protocols do not supply owner information.
    pub owner: Option<String>,
}

#[derive(Default)]
pub struct SshClient {
    usb_owners: Vec<usb::Owner>,
    gateways: Vec<client::Handle<Client>>,
    session: Option<Arc<client::Handle<Client>>>,
}

pub struct Client {
    /// Host used to look up / record the key in `known_hosts`.
    host: String,
    /// Port used to look up / record the key in `known_hosts`.
    port: u16,
    /// When true, accept any host key without verification (dangerous).
    insecure: bool,
    approved: Option<host_key::Change>,
    _usb: Option<Arc<usb::Lease>>,
}

impl SshClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn disconnect(&mut self) -> Result<()> {
        self.usb_owners.clear();
        self.gateways.clear();
        if let Some(session) = self.session.take() {
            // Try to unwrap Arc, if we're the only owner
            match Arc::try_unwrap(session) {
                Ok(session) => {
                    session
                        .disconnect(Disconnect::ByApplication, "", "English")
                        .await?;
                }
                Err(arc_session) => {
                    // Other references exist, just drop our reference
                    drop(arc_session);
                }
            }
        }
        Ok(())
    }

    pub fn is_connected(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| !session.is_closed())
    }

    /// True when the russh session task has exited (sender closed). After a
    /// remote mux/NAT drop the `Handle` can linger in our map while
    /// [`Self::is_closed`] is already true — callers must drop and reopen.
    pub fn is_closed(&self) -> bool {
        match &self.session {
            Some(session) => session.is_closed(),
            None => true,
        }
    }

    /// Create a persistent PTY shell session (like ttyd)
    /// This enables interactive commands like vim, less, more, top, etc.
    pub async fn create_pty_session(&self, cols: u32, rows: u32) -> Result<PtySession> {
        if let Some(session) = &self.session {
            // Open a new SSH channel
            let mut channel = session.channel_open_session().await?;

            // Request PTY with terminal type and dimensions
            // Similar to ttyd's approach: xterm-256color terminal
            channel
                .request_pty(
                    true,             // want_reply
                    "xterm-256color", // terminal type (like ttyd)
                    cols,             // columns
                    rows,             // rows
                    0,                // pixel_width (not used)
                    0,                // pixel_height (not used)
                    &[],              // terminal modes
                )
                .await?;

            // Start interactive shell
            channel.request_shell(true).await?;

            // Create channels for bidirectional communication (like ttyd's pty_buf)
            // Increased capacity for better buffering during fast input
            let (input_tx, mut input_rx) = mpsc::channel::<Vec<u8>>(1000); // Increased from 100
            let (output_tx, output_rx) = mpsc::channel::<Vec<u8>>(128); // Bounded: back-pressure to SSH window

            // Clone channel for input task
            let input_channel = channel.make_writer();
            let cancel = CancellationToken::new();
            let stopping = cancel.clone();

            // Create a channel for resize requests
            let (resize_tx, mut resize_rx) = mpsc::channel::<(u32, u32)>(16);

            // Spawn task to handle input (frontend → SSH)
            // This is similar to ttyd's pty_write and INPUT command handling
            // Key: immediate write + flush for responsiveness
            tokio::spawn(async move {
                let mut writer = input_channel;
                while let Some(data) = input_rx.recv().await {
                    // Write data immediately
                    if let Err(e) = writer.write_all(&data).await {
                        eprintln!("[PTY] Failed to send data to SSH: {}", e);
                        break;
                    }
                    // Critical: flush immediately after write (like ttyd)
                    // This ensures data is sent to PTY without buffering delay
                    if let Err(e) = writer.flush().await {
                        eprintln!("[PTY] Failed to flush data to SSH: {}", e);
                        break;
                    }
                }
            });

            // Spawn task to handle output (SSH → frontend) AND resize requests.
            // The channel must stay in this task because `wait()` requires `&mut self`,
            // but we also need `window_change()` which only requires `&self`.
            // We use `tokio::select!` to multiplex between output reading and resize.
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _=stopping.cancelled()=>{let _=channel.close().await;break;}
                        msg = channel.wait() => {
                            match msg {
                                Some(ChannelMsg::Data { data }) => {
                                    if output_tx.send(data.to_vec()).await.is_err() {
                                        break;
                                    }
                                }
                                Some(ChannelMsg::ExtendedData { data, .. }) => {
                                    // stderr data (also send to output)
                                    if output_tx.send(data.to_vec()).await.is_err() {
                                        break;
                                    }
                                }
                                Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                                    eprintln!("[PTY] Channel closed");
                                    break;
                                }
                                Some(ChannelMsg::ExitStatus { exit_status }) => {
                                    eprintln!("[PTY] Process exited with status: {}", exit_status);
                                }
                                _ => {}
                            }
                        }
                        resize = resize_rx.recv() => {
                            match resize {
                                Some((cols, rows)) => {
                                    if let Err(e) = channel.window_change(cols, rows, 0, 0).await {
                                        eprintln!("[PTY] Failed to send window change: {}", e);
                                    } else {
                                        eprintln!("[PTY] Window changed to {}x{}", cols, rows);
                                    }
                                }
                                None => {
                                    // resize channel closed, session is being torn down
                                    break;
                                }
                            }
                        }
                    }
                }
            });

            Ok(PtySession {
                input_tx,
                output_rx: Arc::new(tokio::sync::Mutex::new(output_rx)),
                resize_tx,
                cancel,
            })
        } else {
            Err(anyhow::anyhow!("Not connected"))
        }
    }

    // ── SFTP file manager (structured, cross-platform) ──────────────────────

    /// Open a fresh SFTP subsystem channel on the live session.
    async fn open_sftp(&self) -> Result<SftpSession> {
        self.negotiate_sftp(true)
            .await?
            .ok_or_else(|| anyhow::anyhow!("SFTP 未启用"))
    }

    /// List a remote directory over SFTP, returning structured metadata. Works
    /// on any SFTP server (Linux, Windows OpenSSH, …) — no `ls` parsing.
    pub async fn sftp_read_dir(&self, path: &str) -> Result<Vec<SftpEntry>> {
        let sftp = self.open_sftp().await?;
        let read_dir = sftp.read_dir(path).await?;

        let mut entries = Vec::new();
        for entry in read_dir {
            let metadata = entry.metadata();
            let file_type = entry.file_type();
            entries.push(SftpEntry {
                name: entry.file_name(),
                is_dir: file_type.is_dir(),
                is_symlink: file_type.is_symlink(),
                size: metadata.size.unwrap_or(0),
                permissions: metadata.permissions().to_string(),
                modified_unix: metadata.mtime.map(|t| t as i64).unwrap_or(0),
                owner: metadata
                    .uid
                    .zip(metadata.gid)
                    .map(|(uid, gid)| format!("{uid}/{gid}")),
            });
        }

        let _ = sftp.close().await;
        Ok(entries)
    }

    /// Resolve a remote path to its canonical absolute form (also used to fetch
    /// the default/home directory via `sftp_realpath(".")`).
    pub async fn sftp_realpath(&self, path: &str) -> Result<String> {
        let sftp = self.open_sftp().await?;
        let real = sftp.canonicalize(path).await?;
        let _ = sftp.close().await;
        Ok(real)
    }

    /// Recursively delete a remote path over SFTP (file, symlink, or directory).
    pub async fn sftp_remove(&self, path: &str) -> Result<()> {
        let sftp = self.open_sftp().await?;
        let result = sftp_remove_recursive(&sftp, path).await;
        let _ = sftp.close().await;
        result
    }

    /// Rename / move a remote path over SFTP.
    pub async fn sftp_rename(&self, from: &str, to: &str) -> Result<()> {
        let sftp = self.open_sftp().await?;
        let result = sftp
            .rename(from, to)
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()));
        let _ = sftp.close().await;
        result
    }
}

fn load_private_key(key_path: &str, passphrase: Option<&str>) -> Result<PrivateKey> {
    let expanded_path = expand_key_path(key_path);

    if !std::path::Path::new(&expanded_path).exists() {
        return Err(anyhow::anyhow!(
            "SSH key file not found: {}. Please check the file path and try again.",
            key_path
        ));
    }

    // Read the key file and normalise CRLF line endings so that keys created or
    // edited on Windows are parsed correctly by russh-keys' PEM/OpenSSH decoder.
    let key_content = std::fs::read_to_string(&expanded_path)
        .map_err(|e| anyhow::anyhow!("Failed to read SSH key file {}: {}", key_path, e))?;
    let key_content = key_content.replace("\r\n", "\n");

    decode_secret_key(&key_content, passphrase).map_err(|e| {
        if e.to_string().contains("encrypted") || e.to_string().contains("passphrase") {
            anyhow::anyhow!(
                "Failed to decrypt SSH key. The key may be encrypted. Please provide the correct passphrase."
            )
        } else {
            anyhow::anyhow!(
                "Failed to load SSH key from {}: {}. Ensure the file is a valid SSH private key (RSA, Ed25519 or ECDSA).",
                key_path, e
            )
        }
    })
}

fn expand_key_path(key_path: &str) -> String {
    if key_path.starts_with("~/") || key_path.starts_with("~\\") {
        if let Some(home) = dirs::home_dir() {
            let home_str = home.to_string_lossy();
            key_path.replacen('~', &home_str, 1)
        } else {
            key_path.to_string()
        }
    } else {
        key_path.to_string()
    }
}

/// Depth-first recursive remove over an open SFTP session: directories are
/// emptied then removed; files and symlinks are unlinked directly. Boxed so the
/// async recursion has a known size.
fn sftp_remove_recursive<'a>(
    sftp: &'a SftpSession,
    path: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let meta = sftp
            .symlink_metadata(path)
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        // Recurse into real directories only (never follow a symlink to a dir).
        if meta.file_type().is_dir() {
            let entries = sftp
                .read_dir(path)
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            for entry in entries {
                let name = entry.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let child = format!("{}/{}", path.trim_end_matches('/'), name);
                sftp_remove_recursive(sftp, &child).await?;
            }
            sftp.remove_dir(path)
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        } else {
            sftp.remove_file(path)
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests;
