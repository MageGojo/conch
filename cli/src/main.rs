//! R-Shell CLI — a Rust-native command-line SSH workspace.
//!
//! Core modules (`ssh`, `native_backend`, `model`, `storage`, `monitor`, `mcp`)
//! are exposed through a `clap`-based command-line interface:
//!
//! - `connections` — manage saved SSH connections in the shared workspace
//! - `exec`        — run a single remote command
//! - `shell`       — open an interactive PTY shell
//! - `ls`          — list a remote directory
//! - `upload` / `download` — single-file SFTP transfer
//! - `stats`       — snapshot remote system resource usage
//! - `mcp`         — run the local MCP server

mod service;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};

use r_shell_core::model::SavedConnection;
use r_shell_core::native_backend::{
    AuthMethod, NativeConnectionManager, RemoteFileEntry, SshConfig,
};
use r_shell_core::{connections, mcp, monitor, storage};

/// R-Shell — a command-line SSH workspace (connections, exec, shell, SFTP, MCP).
#[derive(Parser, Debug)]
#[command(name = "r-shell", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Expose Conch as an Agent Client Protocol agent to an external client.
    Acp {
        #[arg(long, required = true)]
        stdio: bool,
    },
    /// Show connection commands, check or provision one remote service.
    Service(service::Options),
    /// Git over a saved SSH connection. Mutating actions require --confirm.
    Git {
        #[arg(short = 'c', long)]
        connection: String,
        #[arg(value_parser=["refs","status","clone","pull","push"])]
        action: String,
        #[arg(long, default_value = "")]
        local: String,
        #[arg(long, default_value = "")]
        remote: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Manage saved SSH connections.
    #[command(subcommand)]
    Connections(ConnectionsCommand),

    /// Run a single command on a remote host and print its output.
    Exec(ExecArgs),

    /// Open an interactive shell (PTY) on a remote host.
    Shell(TargetArgs),

    /// List a remote directory.
    Ls(LsArgs),

    /// Upload a local file to a remote host over SFTP.
    Upload(UploadArgs),

    /// Download a remote file to the local machine over SFTP.
    Download(DownloadArgs),

    /// Print a one-shot snapshot of remote system resource usage.
    Stats {
        #[command(flatten)]
        target: TargetArgs,
        #[arg(long)]
        json: bool,
    },
    /// Forward a loopback port to a destination reached from an SSH host.
    Forward {
        #[command(flatten)]
        target: TargetArgs,
        #[arg(long, default_value_t = 0)]
        listen: u16,
        #[arg(long, default_value = "127.0.0.1")]
        destination: String,
        #[arg(long)]
        destination_port: u16,
    },

    /// Run a temporary, key-only OpenSSH server for the current account (Ctrl-C to stop).
    Office {
        /// Explicit local LAN, VPN or loopback address, including unprivileged port.
        #[arg(long, default_value = "127.0.0.1:2222")]
        listen: std::net::SocketAddr,
        /// Path to the client computer's PUBLIC key (.pub), never a private key.
        #[arg(long)]
        client_public_key: std::path::PathBuf,
    },

    /// Run the local MCP server.
    ///
    /// Default: Streamable HTTP on `127.0.0.1:9123/mcp`.
    /// Pass `--stdio` for Cursor (avoids Chromium loopback `net::ERR_FAILED`).
    Mcp(McpArgs),
}

#[derive(Args, Debug)]
struct McpArgs {
    /// Local client alias for audit entries.
    #[arg(long, default_value = "local")]
    client: String,
    /// Scope the client to saved connections (repeatable). Without scope options,
    /// HTTP grants all tools to the token holder; stdio grants no targets.
    #[arg(long = "allow")]
    targets: Vec<String>,
    /// Optional absolute remote root for file reads and listings.
    #[arg(long)]
    read_root: Option<String>,
    /// Offer exec, still requiring interactive local approval per request.
    #[arg(long)]
    allow_exec: bool,
    /// Offer file writes under --read-root, subject to local approval.
    #[arg(long, requires = "read_root")]
    allow_write: bool,
    #[arg(long)]
    allow_manage: bool,
    #[arg(long)]
    allow_adhoc: bool,
    #[arg(long, default_value_t = 30)]
    minutes: u64,
    /// Serve MCP over stdio JSON-RPC (recommended for Cursor mcp.json `command`).
    #[arg(long)]
    stdio: bool,
    /// Only accept the latest MCP revision (per-request metadata, no initialize).
    #[arg(long)]
    stateless: bool,
    /// Loopback HTTP port (0 lets the OS choose a free port).
    #[arg(long, conflicts_with = "stdio")]
    port: Option<u16>,
}

#[derive(Subcommand, Debug)]
enum ConnectionsCommand {
    /// Preview static SSH profiles, then repeat with --approve <digest> to insert them atomically.
    ImportOpenssh {
        file: std::path::PathBuf,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        approve: Option<String>,
    },
    /// Migrate legacy data and seal the original in a verified recovery archive.
    Migrate,
    /// Recover the exact pre-migration JSON (contains secrets) to a NEW file.
    RecoverOriginal { output: std::path::PathBuf },
    /// List all saved connections.
    List(ListArgs),
    /// Add a new saved connection.
    Add(AddArgs),
    /// Update fields of an existing saved connection.
    Update(UpdateArgs),
    /// Remove a saved connection.
    Remove(RemoveArgs),
}

#[derive(Args, Debug)]
struct ListArgs {
    /// Output as JSON instead of a table.
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct AddArgs {
    #[arg(long,default_value="ssh",value_parser=["ssh","sftp","git","ftp","ftps","adb"])]
    protocol: String,
    #[arg(long)]
    jump: Option<String>,
    /// Display name for the connection.
    #[arg(long)]
    name: String,
    /// Remote host (IP or hostname).
    #[arg(long)]
    host: String,
    /// SSH username.
    #[arg(long)]
    username: String,
    /// Defaults to 22 (SSH/SFTP/Git), 21 (FTP/explicit FTPS), 5555 (ADB).
    #[arg(long)]
    port: Option<u16>,
    /// Authentication method.
    #[arg(long, value_enum, default_value_t = AuthKind::Password)]
    auth: AuthKind,
    /// Password (for password auth). Prefer the interactive prompt for secrets.
    #[arg(long)]
    password: Option<String>,
    /// Private key path (for publickey auth).
    #[arg(long)]
    key_path: Option<String>,
    /// Private key passphrase (for an encrypted key).
    #[arg(long)]
    passphrase: Option<String>,
    /// Folder to organize this connection under.
    #[arg(long, default_value = "All Connections")]
    folder: String,
    /// Free-form description.
    #[arg(long, default_value = "")]
    description: String,
}

#[derive(Args, Debug)]
struct UpdateArgs {
    /// Connection id (see `connections list`).
    connection_id: String,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    host: Option<String>,
    #[arg(long)]
    username: Option<String>,
    #[arg(long)]
    port: Option<u16>,
    #[arg(long, value_enum)]
    auth: Option<AuthKind>,
    #[arg(long)]
    password: Option<String>,
    #[arg(long)]
    key_path: Option<String>,
    #[arg(long)]
    passphrase: Option<String>,
    #[arg(long)]
    folder: Option<String>,
    #[arg(long)]
    description: Option<String>,
}

#[derive(Args, Debug)]
struct RemoveArgs {
    /// Connection id (see `connections list`).
    connection_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum AuthKind {
    Password,
    Publickey,
    Agent,
}

/// Flags shared by every command that needs to reach a remote host. A target is
/// either a saved connection (by id or name) or an ad-hoc `--host`/`--user`.
#[derive(Args, Debug, Clone)]
struct TargetArgs {
    /// Authenticate through the local SSH agent.
    #[arg(long,conflicts_with_all=["key_path","password"])]
    agent: bool,
    /// Saved SSH gateway (name or ID).
    #[arg(long)]
    jump: Option<String>,
    /// Saved connection id or name to use.
    #[arg(long, short = 'c')]
    connection: Option<String>,

    /// Ad-hoc host (IP or hostname). Use instead of `--connection`.
    #[arg(long)]
    host: Option<String>,
    /// Ad-hoc SSH username (used with `--host`).
    #[arg(long, short = 'u')]
    user: Option<String>,
    /// Ad-hoc SSH port (used with `--host`).
    #[arg(long, short = 'p', default_value_t = 22)]
    port: u16,
    /// Ad-hoc password (used with `--host`).
    #[arg(long)]
    password: Option<String>,
    /// Ad-hoc private key path (used with `--host`).
    #[arg(long)]
    key_path: Option<String>,
    /// Ad-hoc private key passphrase (used with `--host`).
    #[arg(long)]
    passphrase: Option<String>,

    /// Skip SSH host-key verification (DANGEROUS: disables MITM protection).
    #[arg(long)]
    insecure: bool,
}

#[derive(Args, Debug)]
struct ExecArgs {
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    target: TargetArgs,
    /// The command to run on the remote host.
    #[arg(required = true, trailing_var_arg = true)]
    command: Vec<String>,
}

#[derive(Args, Debug)]
struct LsArgs {
    #[command(flatten)]
    target: TargetArgs,
    /// Remote directory to list.
    #[arg(default_value = ".")]
    path: String,
    /// Output as JSON instead of a table.
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UploadArgs {
    /// Resume a verified .conch-part SSH transfer.
    #[arg(long)]
    resume: bool,
    #[command(flatten)]
    target: TargetArgs,
    /// Local file to upload.
    local_path: String,
    /// Remote destination path.
    remote_path: String,
}

#[derive(Args, Debug)]
struct DownloadArgs {
    /// Resume a verified .conch-part SSH transfer.
    #[arg(long)]
    resume: bool,
    #[command(flatten)]
    target: TargetArgs,
    /// Remote file to download.
    remote_path: String,
    /// Local destination path.
    local_path: String,
}

#[derive(Debug)]
struct Exit(i32);
impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "remote status {}", self.0)
    }
}
impl std::error::Error for Exit {}
fn main() {
    if let Err(error) = run() {
        if let Some(exit) = error.downcast_ref::<Exit>() {
            std::process::exit(exit.0)
        }
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    if let Some(result) = r_shell_core::git::transport_mode() {
        return result;
    }
    let cli = Cli::parse();

    match cli.command {
        Command::Acp { stdio: _ } => mcp::acp::stdio(),
        Command::Service(options) => block_on(service::run(options)),
        Command::Git {
            connection,
            action,
            local,
            remote,
            branch,
            confirm,
        } => block_on(async move {
            if !confirm && !matches!(action.as_str(), "status" | "refs") {
                bail!("confirm Git changes with --confirm")
            }
            let catalog = storage::load_workspace()?;
            let c = connections::select(&catalog.connections, &connection, true)?;
            println!(
                "{}",
                r_shell_core::git::run(&c.id, &action, &local, &remote, &branch).await?
            );
            Ok(())
        }),
        Command::Connections(cmd) => run_connections(cmd),
        Command::Exec(args) => block_on(cmd_exec(args)),
        Command::Shell(target) => block_on(cmd_shell(target)),
        Command::Ls(args) => block_on(cmd_ls(args)),
        Command::Upload(args) => block_on(cmd_upload(args)),
        Command::Download(args) => block_on(cmd_download(args)),
        Command::Stats { target, json } => block_on(cmd_stats(target, json)),
        Command::Forward {
            target,
            listen,
            destination,
            destination_port,
        } => block_on(with_connection(&target, |manager| async move {
            let forwarding = manager
                .forward(CONNECTION_ID, listen, &destination, destination_port)
                .await?;
            println!("Listening on 127.0.0.1:{}", forwarding.port);
            while forwarding.running() {
                tokio::select! {r=tokio::signal::ctrl_c()=>{r?;break},_=tokio::time::sleep(Duration::from_secs(1))=>{}}
            }
            forwarding.stop().await;
            Ok(())
        })),
        Command::Office {
            listen,
            client_public_key,
        } => block_on(async move {
            let key = std::fs::read_to_string(client_public_key)?;
            let mut listener = r_shell_core::office::Office::start(listen, &key).await?;
            println!(
                "SSH {}@{} port {}  host key: {}  (Ctrl-C stops new connections)",
                listener.user,
                listen.ip(),
                listen.port(),
                listener.fingerprint
            );
            loop {
                tokio::select! {
                    r=tokio::signal::ctrl_c()=>{r?;return listener.stop().await}
                    _=tokio::time::sleep(Duration::from_secs(1))=>if !listener.running(){bail!("SSH listener stopped")}
                }
            }
        }),
        Command::Mcp(args) => block_on(cmd_mcp(args)),
    }
}

/// Build a fresh multi-threaded Tokio runtime and drive `future` to completion.
fn block_on<F: std::future::Future<Output = Result<()>>>(future: F) -> Result<()> {
    let runtime = tokio::runtime::Runtime::new().context("failed to create Tokio runtime")?;
    runtime.block_on(future)
}

// ---------------------------------------------------------------------------
// connections subcommands (synchronous: pure workspace.json read/modify/write)
// ---------------------------------------------------------------------------

fn run_connections(cmd: ConnectionsCommand) -> Result<()> {
    match cmd {
        ConnectionsCommand::ImportOpenssh {
            file,
            user,
            approve,
        } => {
            let fallback = user
                .or_else(|| {
                    std::env::var("USER")
                        .or_else(|_| std::env::var("USERNAME"))
                        .ok()
                })
                .unwrap_or_default();
            println!(
                "{}",
                r_shell_core::openssh::import(&file, &fallback, approve.as_deref())?
            );
            Ok(())
        }
        ConnectionsCommand::Migrate => {
            println!("{} connections", storage::migrate()?);
            Ok(())
        }
        ConnectionsCommand::RecoverOriginal { output } => storage::export_original(&output),
        ConnectionsCommand::List(args) => connections_list(args),
        ConnectionsCommand::Add(args) => connections_add(args),
        ConnectionsCommand::Update(args) => connections_update(args),
        ConnectionsCommand::Remove(args) => connections_remove(args),
    }
}

fn connections_list(args: ListArgs) -> Result<()> {
    let workspace = storage::load_workspace()?;

    if args.json {
        let sanitized: Vec<_> = workspace
            .connections
            .iter()
            .map(SavedConnection::sanitized)
            .collect();
        println!("{}", serde_json::to_string_pretty(&sanitized)?);
        return Ok(());
    }

    if workspace.connections.is_empty() {
        println!("No saved connections. Add one with `r-shell connections add`.");
        return Ok(());
    }

    println!(
        "{:<20}  {:<22}  {:<22}  {:<10}  FOLDER",
        "ID", "NAME", "HOST", "AUTH"
    );
    for connection in &workspace.connections {
        let host = format!(
            "{}@{}:{}",
            connection.username, connection.host, connection.port
        );
        println!(
            "{:<20}  {:<22}  {:<22}  {:<10}  {}",
            truncate(&connection.id, 20),
            truncate(&connection.name, 22),
            truncate(&host, 22),
            connection.auth_method,
            connection.folder,
        );
    }
    Ok(())
}

fn connections_add(args: AddArgs) -> Result<()> {
    // Validation, trimming, folder defaulting, and persistence all live in
    // `r_shell_core::connections` so the CLI and the desktop GUI stay in sync.
    let (protocol, port) = match args.protocol.as_str() {
        "ftp" | "ftps" => (args.protocol.clone(), 21),
        "adb" => ("ADB".into(), 5555),
        _ => ("SSH".into(), 22),
    };
    let mut tags = Vec::new();
    if matches!(args.protocol.as_str(), "sftp" | "git") {
        tags.push(format!("open:{}", args.protocol));
    }
    if let Some(jump) = args.jump {
        if protocol != "SSH" {
            bail!("only SSH supports jump hosts")
        }
        tags.push(format!("jump:{jump}"));
    }
    let connection = connections::add(connections::NewConnection {
        protocol,
        name: args.name,
        host: args.host,
        username: args.username,
        port: args.port.unwrap_or(port),
        auth_method: auth_kind_label(args.auth),
        folder: args.folder,
        description: args.description,
        tags,
        password: args.password,
        private_key_path: args.key_path,
        passphrase: args.passphrase,
    })?;

    println!("Added connection {}", connection.id);
    Ok(())
}

fn connections_update(args: UpdateArgs) -> Result<()> {
    let connection = connections::update(
        &args.connection_id,
        connections::ConnectionPatch {
            protocol: None,
            name: args.name,
            host: args.host,
            username: args.username,
            port: args.port,
            auth_method: args.auth.map(auth_kind_label),
            folder: args.folder,
            description: args.description,
            tags: None,
            password: args.password,
            private_key_path: args.key_path,
            passphrase: args.passphrase,
        },
    )?;

    println!("Updated connection {}", connection.id);
    Ok(())
}

fn connections_remove(args: RemoveArgs) -> Result<()> {
    let removed = connections::remove(&args.connection_id)?;
    println!("Removed connection {} ({})", removed.id, removed.name);
    Ok(())
}

fn auth_kind_label(auth: AuthKind) -> String {
    match auth {
        AuthKind::Password => "password",
        AuthKind::Publickey => "publickey",
        AuthKind::Agent => "agent",
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Remote-target resolution
// ---------------------------------------------------------------------------

const CONNECTION_ID: &str = "cli";

async fn connect(target: &TargetArgs) -> Result<Arc<NativeConnectionManager>> {
    use r_shell_core::ios_ssh::ExecProfile;
    let manager = Arc::new(NativeConnectionManager::new());
    let (mut config, profile) = if let Some(reference) = &target.connection {
        if target.host.is_some() {
            bail!("choose a saved connection or an inline host")
        }
        let mut c = connections::resolve(reference)?;
        if c.is_ftp() {
            bail!("FTP 连接仅支持 ls、upload、download")
        }
        if c.protocol == "ADB" {
            if target.jump.is_some() || target.agent {
                bail!("ADB does not support SSH jump hosts or agent authentication")
            }
            manager
                .create_adb_connection(CONNECTION_ID.into(), format!("{}:{}", c.host, c.port))
                .await?;
            return Ok(manager);
        }
        if target.agent {
            c.auth_method = "agent".into();
        }
        if let Some(path) = &target.key_path {
            c.auth_method = "publickey".into();
            c.private_key_path = Some(path.clone());
        }
        if target.passphrase.is_some() {
            c.passphrase = target.passphrase.clone();
        }
        if target.password.is_some() {
            c.password = target.password.clone();
        }
        if c.auth_method == "password" && c.password.as_deref().unwrap_or_default().is_empty() {
            c.password = Some(prompt_password("SSH password: ")?);
        }
        (
            connections::build_ssh_config(&c, target.insecure)?,
            Some(ExecProfile::from_connection(&c)),
        )
    } else {
        let host = target
            .host
            .clone()
            .context("provide --connection or --host")?;
        let username = target
            .user
            .clone()
            .context("--user is required with --host")?;
        let auth_method = if target.agent {
            AuthMethod::Agent
        } else if let Some(path) = &target.key_path {
            AuthMethod::PublicKey {
                key_path: path.clone(),
                passphrase: target.passphrase.clone(),
            }
        } else {
            AuthMethod::Password {
                password: match &target.password {
                    Some(p) => p.clone(),
                    None => prompt_password("SSH password: ")?,
                },
            }
        };
        (
            SshConfig {
                host,
                username,
                port: target.port,
                auth_method,
                insecure: target.insecure,
                usb: None,
                jump: None,
            },
            None,
        )
    };
    if let Some(jump) = &target.jump {
        config.jump = Some(Box::new(connections::build_ssh_config(
            &connections::resolve(jump)?,
            false,
        )?));
    }
    manager
        .create_connection_with_profile(CONNECTION_ID.into(), config, profile)
        .await?;
    Ok(manager)
}

/// Connect to the resolved target and hand the live manager to `body`.
async fn with_connection<F, Fut, T>(target: &TargetArgs, body: F) -> Result<T>
where
    F: FnOnce(Arc<NativeConnectionManager>) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let manager = connect(target).await?;

    let result = body(manager.clone()).await;
    let _ = manager.close_connection(CONNECTION_ID).await;
    result
}

// ---------------------------------------------------------------------------
// One-shot remote commands
// ---------------------------------------------------------------------------

async fn cmd_exec(args: ExecArgs) -> Result<()> {
    let command = args.command.join(" ");
    with_connection(&args.target, |manager| async move {
        let result = manager.execute_result(CONNECTION_ID, &command).await?;
        if args.json {
            println!("{}", serde_json::to_string(&result)?);
        } else {
            std::io::stdout().write_all(result.stdout.as_bytes())?;
            std::io::stdout().flush()?;
            std::io::stderr().write_all(result.stderr.as_bytes())?;
            if result.truncated {
                eprintln!("output truncated");
            }
            if !result.completed {
                eprintln!("remote outcome unknown; do not retry automatically");
            }
            if let Some(signal) = &result.signal {
                eprintln!("terminated by {signal}");
            }
        }
        if !result.success() {
            let code = result
                .exit_code
                .filter(|n| result.completed && *n > 0 && *n <= 255)
                .unwrap_or(255);
            return Err(Exit(code as i32).into());
        }
        Ok(())
    })
    .await
}

async fn ftp_target(target: &TargetArgs) -> Result<Option<r_shell_core::ftp::Client>> {
    let Some(reference) = &target.connection else {
        return Ok(None);
    };
    let workspace = storage::load_workspace()?;
    let profile = connections::select(&workspace.connections, reference, true)?;
    if !profile.is_ftp() {
        return Ok(None);
    }
    if target.host.is_some()
        || target.agent
        || target.key_path.is_some()
        || target.jump.is_some()
        || target.insecure
    {
        bail!("FTP 连接不能与 SSH 参数混用");
    }
    let mut c = connections::find(&profile.id)?;
    if let Some(password) = &target.password {
        c.password = Some(password.clone());
    }
    if c.password.is_none() {
        c.password = Some(prompt_password("FTP password: ")?);
    }
    Ok(Some(r_shell_core::ftp::Client::connect(&c).await?))
}

async fn cmd_ls(args: LsArgs) -> Result<()> {
    let path = args.path.clone();
    let as_json = args.json;
    if let Some(mut ftp) = ftp_target(&args.target).await? {
        use r_shell_core::native_backend::RemoteFileKind;
        let (_, rows) = ftp.list(&path).await?;
        let files: Vec<_> = rows
            .into_iter()
            .map(|r| RemoteFileEntry {
                name: r.name,
                kind: if r.is_dir {
                    RemoteFileKind::Directory
                } else if r.is_symlink {
                    RemoteFileKind::Symlink
                } else {
                    RemoteFileKind::File
                },
                permissions: r.permissions,
                size: r.size.to_string(),
                modified: r.modified_unix.to_string(),
            })
            .collect();
        ftp.quit().await;
        return print_directory(&files, as_json);
    }
    with_connection(&args.target, |manager| async move {
        let entries = manager.list_directory(CONNECTION_ID, &path).await?;
        print_directory(&entries, as_json)
    })
    .await
}

use r_shell_core::{native_backend::transfer::Direction, ssh::transfer::Transfer};
async fn transfer(
    target: &TargetArgs,
    direction: Direction,
    local: String,
    remote: String,
    resume: bool,
) -> Result<()> {
    use std::io::IsTerminal;
    if let Some(mut ftp) = ftp_target(target).await? {
        let control = Transfer {
            resume,
            ..Default::default()
        };
        let task = ftp.transfer(direction, &local, &remote, &control, |_, _| {});
        tokio::pin!(task);
        let n = tokio::select! {r=&mut task=>r,_=tokio::signal::ctrl_c()=>{control.cancel.cancel();task.await}}?;
        println!("FTP: {n} bytes");
        return Ok(());
    }
    with_connection(target, |manager| async move {
        let control = Transfer {
            resume,
            ..Default::default()
        };
        let show = std::io::stderr().is_terminal();
        let mut last = std::time::Instant::now();
        let task = manager.transfer(
            CONNECTION_ID,
            direction,
            &local,
            &remote,
            &control,
            |n, total| {
                if show && (last.elapsed() >= Duration::from_millis(150) || n == total) {
                    eprint!("\r{} / {} bytes", n, total);
                    last = std::time::Instant::now();
                }
            },
        );
        tokio::pin!(task);
        let result = tokio::select! {
            r=&mut task=>r,
            _=tokio::signal::ctrl_c()=>{control.cancel.cancel();task.await}
        };
        if show {
            eprintln!();
        }
        let bytes = result?;
        println!(
            "{} {} bytes",
            if direction == Direction::Upload {
                "Uploaded"
            } else {
                "Downloaded"
            },
            bytes
        );
        Ok(())
    })
    .await
}
async fn cmd_upload(args: UploadArgs) -> Result<()> {
    transfer(
        &args.target,
        Direction::Upload,
        args.local_path,
        args.remote_path,
        args.resume,
    )
    .await
}
async fn cmd_download(args: DownloadArgs) -> Result<()> {
    transfer(
        &args.target,
        Direction::Download,
        args.local_path,
        args.remote_path,
        args.resume,
    )
    .await
}

async fn cmd_stats(target: TargetArgs, json: bool) -> Result<()> {
    with_connection(&target, |manager| async move {
        let stats = manager.sample_stats(CONNECTION_ID).await?;
        if json {
            println!("{}", serde_json::to_string(&stats)?);
        } else {
            print_stats(&stats);
        }
        Ok(())
    })
    .await
}

async fn cmd_mcp(args: McpArgs) -> Result<()> {
    let mode = if args.stateless {
        mcp::McpMode::Stateless
    } else {
        mcp::McpMode::Compatible
    };
    let grant = mcp::Grant {
        client: args.client,
        targets: args.targets,
        root: args.read_root,
        exec: args.allow_exec,
        write: args.allow_write,
        manage: args.allow_manage,
        adhoc: args.allow_adhoc,
        minutes: args.minutes,
    };
    let token = if args.stdio {
        mcp::new_token()
    } else {
        std::env::var("CONCH_MCP_TOKEN").context(
            "HTTP requires CONCH_MCP_TOKEN from your secret manager; use --stdio for a local pipe",
        )?
    };
    let scoped = !grant.targets.is_empty()
        || grant.root.is_some()
        || grant.exec
        || grant.write
        || grant.manage
        || grant.adhoc;
    let bridge = if args.stdio || scoped {
        mcp::McpBridge::for_client(mode, grant, token, false)?
    } else {
        eprintln!("MCP HTTP: the bearer token authorizes all connections and tools.");
        mcp::McpBridge::authenticated_http(mode, grant.client, grant.minutes, token, None)?
    };
    if args.stdio {
        // stdout is the MCP framing channel — never println! here.
        eprintln!("Conch MCP server (stdio) ready");
        mcp::start_mcp_stdio(bridge).await
    } else {
        eprintln!("Press Ctrl-C to stop. For Cursor, prefer: r-shell mcp --stdio");
        mcp::start_mcp_on_port(bridge, args.port.unwrap_or(mcp::MCP_PORT)).await
    }
}

// ---------------------------------------------------------------------------
// Interactive PTY shell
// ---------------------------------------------------------------------------

async fn cmd_shell(target: TargetArgs) -> Result<()> {
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

    let manager = connect(&target).await?;

    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    manager
        .start_pty_session(CONNECTION_ID, cols as u32, rows as u32)
        .await
        .context("failed to start PTY session")?;

    enable_raw_mode().context("failed to enable raw terminal mode")?;
    let result = run_pty_loop(manager.clone()).await;
    let _ = disable_raw_mode();
    let _ = manager.close_connection(CONNECTION_ID).await;

    // Restore a sane cursor position after raw-mode output.
    println!();
    result
}

/// Pump bytes between the local terminal and the remote PTY until either side
/// closes. Local stdin is read on a blocking thread; remote output is polled.
async fn run_pty_loop(manager: Arc<NativeConnectionManager>) -> Result<()> {
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);

    // Blocking stdin reader. Raw mode delivers bytes as they are typed.
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buffer = [0u8; 1024];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    if stdin_tx.blocking_send(buffer[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let mut stdout = std::io::stdout();
    let mut resize = tokio::time::interval(Duration::from_millis(200));
    let mut prior = None;
    loop {
        tokio::select! {
            _=resize.tick()=>{
                if let Ok(size)=crossterm::terminal::size() && prior!=Some(size){
                    manager.resize_pty(CONNECTION_ID,size.0.into(),size.1.into()).await?;prior=Some(size);
                }
            }
            maybe_input = stdin_rx.recv() => {
                match maybe_input {
                    Some(data) => {
                        // Ctrl-] (0x1d) is a local escape to force-quit the shell.
                        if data.contains(&0x1d) {
                            break;
                        }
                        manager.write_pty_input(CONNECTION_ID, data).await?;
                    }
                    None => break,
                }
            }
            output = manager.read_pty_output(CONNECTION_ID) => {
                match output {
                    Ok(Some(data)) => {
                        stdout.write_all(&data)?;
                        stdout.flush()?;
                    }
                    Ok(None) => {
                        // Timed out with no output; loop again to check stdin.
                    }
                    Err(_) => break,
                }
            }
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Output formatting helpers
// ---------------------------------------------------------------------------

fn print_directory(entries: &[RemoteFileEntry], as_json: bool) -> Result<()> {
    if as_json {
        let rows: Vec<_> = entries
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "name": entry.name,
                    "kind": entry.kind.label(),
                    "permissions": entry.permissions,
                    "size": entry.size,
                    "modified": entry.modified,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    for entry in entries {
        println!(
            "{:<4}  {:<11}  {:>10}  {:<16}  {}",
            entry.kind.label(),
            entry.permissions,
            entry.size,
            entry.modified,
            entry.name,
        );
    }
    Ok(())
}

fn print_stats(stats: &monitor::SystemStats) {
    println!(
        "OS:      {}",
        if stats.os.is_empty() {
            "unknown"
        } else {
            &stats.os
        }
    );
    println!("Uptime:  {}", monitor::format_uptime(stats.uptime_secs));
    println!(
        "CPU:     {:.1}%  ({} cores, load {:.2})",
        stats.cpu_percent, stats.cpu_cores, stats.load1
    );
    println!(
        "Memory:  {:.1}%  ({})",
        stats.mem_percent,
        monitor::format_kb_pair(stats.mem_used_kb, stats.mem_total_kb)
    );
    if stats.swap_total_kb > 0 {
        println!(
            "Swap:    {:.1}%  ({})",
            stats.swap_percent,
            monitor::format_kb_pair(stats.swap_used_kb, stats.swap_total_kb)
        );
    }
    println!(
        "Disk:    {:.1}%  ({})",
        stats.disk_percent,
        monitor::format_kb_pair(stats.disk_used_kb, stats.disk_total_kb)
    );
    println!(
        "Network: down {}  up {}",
        monitor::format_rate(stats.net_rx_per_sec),
        monitor::format_rate(stats.net_tx_per_sec)
    );
}

/// Read a secret from the controlling terminal without echoing it.
fn prompt_password(prompt: &str) -> Result<String> {
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

    eprint!("{prompt}");
    std::io::stderr().flush().ok();

    enable_raw_mode().context("failed to read password")?;
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = disable_raw_mode();
            eprintln!();
        }
    }
    let _restore = Restore;
    let mut bytes = Vec::new();
    let mut stdin = std::io::stdin().lock();
    let mut byte = [0];
    while stdin.read(&mut byte)? != 0 {
        match byte[0] {
            10 | 13 => break,
            3 => bail!("aborted"),
            127 | 8 => {
                while let Some(ch) = bytes.pop() {
                    if ch & 0xc0 != 0x80 {
                        break;
                    }
                }
            }
            other => bytes.push(other),
        }
    }
    String::from_utf8(bytes).map_err(|_| anyhow!("password is not UTF-8"))
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        let mut result: String = value.chars().take(max.saturating_sub(1)).collect();
        result.push('…');
        result
    }
}
