mod access;
pub mod acp;
mod activity;
mod gate;
mod remember;
pub use access::{Grant, new_token};
pub use activity::{Activity, audit_history, preview_text};
use axum::{
    Router,
    body::Body,
    http::{
        HeaderName, HeaderValue, Method, Request, StatusCode,
        header::{
            ACCEPT, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
            ACCESS_CONTROL_ALLOW_ORIGIN, HOST, ORIGIN,
        },
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
pub use remember::{DesktopGrants, Protocol};
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, Implementation, ProtocolVersion, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    result::Result as StdResult,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio_util::sync::CancellationToken;

use crate::model::SavedConnection;
use crate::native_backend::{
    AuthMethod, SshConfig,
    session::{Sessions, Target},
};
use crate::{connections, storage};

pub const MCP_PORT: u16 = 9123;
pub const MCP_ENDPOINT_PATH: &str = "/mcp";
pub const MCP_ENDPOINT: &str = "http://127.0.0.1:9123/mcp";

static MCP_SERVER_RUNNING: AtomicBool = AtomicBool::new(false);

/// Only MCP transport state changes. Open SSH connections remain process-local.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpMode {
    #[default]
    Compatible,
    Stateless,
}

pub fn latest_protocol() -> &'static str {
    static VERSION: ProtocolVersion = ProtocolVersion::LATEST;
    VERSION.as_str()
}

/// Each bridge owns one client grant, its approval queue and its own live session pool.
pub struct McpBridge {
    mode: McpMode,
    access: access::Access,
    activity: Option<Activity>,
    sessions: Sessions,
}
impl McpBridge {
    pub fn new() -> Arc<Self> {
        Self::with_mode(McpMode::Compatible)
    }
    pub fn with_mode(mode: McpMode) -> Arc<Self> {
        Self::for_client(mode, Grant::default(), new_token(), false).expect("valid empty grant")
    }
    async fn maintain(&self) {
        loop {
            tokio::select! {
                _=self.access.revoked.cancelled()=>break,
                _=self.access.expired()=>break,
                _=tokio::time::sleep(std::time::Duration::from_secs(5))=>self.sweep().await,
            }
        }
        self.revoke();
        self.sweep().await;
    }
    fn auth_method_label(auth_method: &SshAuthMethod) -> &'static str {
        match auth_method {
            SshAuthMethod::Agent => "agent",
            SshAuthMethod::Password => "password",
            SshAuthMethod::PublicKey => "publickey",
        }
    }

    fn list_connections(&self) -> StdResult<Value, String> {
        let workspace = storage::load_workspace().map_err(|e| e.to_string())?;
        let connections = workspace
            .connections
            .iter()
            .filter(|c| self.access.allowed(&workspace, c))
            .map(SavedConnection::sanitized)
            .collect::<Vec<_>>();
        Ok(json!({ "connections": connections }))
    }

    fn list_tabs(&self) -> StdResult<Value, String> {
        // The CLI build has no concept of open terminal tabs.
        Ok(json!({ "tabs": [] }))
    }

    fn create_connection(&self, params: CreateSshConnectionParams) -> StdResult<Value, String> {
        let built = build_connection_from_mcp(params)?;

        let saved = storage::insert(built).map_err(|e| e.to_string())?;
        Ok(json!({"connection":saved.sanitized()}))
    }

    fn update_connection(&self, p: UpdateSshConnectionParams) -> StdResult<Value, String> {
        let patch = connections::ConnectionPatch {
            name: p.name,
            host: p.host,
            username: p.username,
            port: p.port,
            auth_method: p
                .auth_method
                .as_ref()
                .map(|v| Self::auth_method_label(v).to_owned()),
            // An empty credential from a client form means "leave unchanged",
            // just like the desktop editor. Explicit clearing belongs to the CLI.
            password: p.password.filter(|value| !value.is_empty()),
            private_key_path: p.private_key_path.filter(|value| !value.is_empty()),
            passphrase: p.passphrase.filter(|value| !value.is_empty()),
            folder: p.folder,
            tags: p.tags,
            description: p.description,
            ..Default::default()
        };
        let updated = connections::update(&p.connection_id, patch).map_err(|e| e.to_string())?;
        Ok(json!({"connection":updated.sanitized()}))
    }

    fn delete_connection(&self, p: DeleteSshConnectionParams) -> StdResult<Value, String> {
        let removed = connections::remove(&p.connection_id).map_err(|e| e.to_string())?;
        Ok(json!({"connection":removed.sanitized(),"closed_tabs":[],
            "open_tabs_preserved":!p.close_open_tabs}))
    }

    fn dispatch(&self, tool: &str, params: Value) -> StdResult<Value, String> {
        match tool {
            "r_shell_ssh_connections_list" => self.list_connections(),
            "r_shell_ssh_tabs_list" => self.list_tabs(),
            "r_shell_ssh_connection_create" => self.create_connection(parse_params(params)?),
            "r_shell_ssh_connection_update" => self.update_connection(parse_params(params)?),
            "r_shell_ssh_connection_delete" => self.delete_connection(parse_params(params)?),
            other => Err(format!("Unknown MCP tool: {other}")),
        }
    }

    // -- Persistent session tools -------------------------------------------
    //
    // These keep one SSH connection alive inside `self.sessions`, keyed by a
    // `session_id`, so subsequent exec/read/write calls reuse the same socket.

    /// Build an [`SshConfig`] for `ssh_session_open`, resolving either a saved
    /// connection (by id/name) or ad-hoc host params. Credential overrides in
    /// the params win over anything stored on the saved connection.
    fn resolve_open_config(
        &self,
        params: &OpenSessionParams,
    ) -> StdResult<(String, SshConfig, crate::ios_ssh::ExecProfile), String> {
        if let Some(reference) = params
            .connection
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
        {
            let connection = &connections::resolve(reference).map_err(|e| e.to_string())?;
            let mut saved = connection.clone();
            if params.password.as_deref().is_some_and(|v| !v.is_empty()) {
                saved.password = params.password.clone();
            }
            if params.private_key_path.is_some() {
                saved.private_key_path = params.private_key_path.clone();
            }
            if params.passphrase.as_deref().is_some_and(|v| !v.is_empty()) {
                saved.passphrase = params.passphrase.clone();
            }
            let config = connections::build_ssh_config(&saved, params.insecure)
                .map_err(|e| e.to_string())?;
            let mut profile = crate::ios_ssh::ExecProfile::from_connection(&saved);
            apply_session_profile_overrides(&mut profile, params);
            return Ok((saved.id, config, profile));
        }

        // Ad-hoc target.
        let host = params
            .host
            .clone()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "provide either `connection` or `host`".to_string())?;
        let username = params
            .username
            .clone()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "`username` is required when using `host`".to_string())?;
        let port = params.port.unwrap_or(22);
        if port == 0 {
            return Err("port must be greater than 0".to_string());
        }

        let auth_method = if let Some(key_path) = params
            .private_key_path
            .clone()
            .filter(|value| !value.trim().is_empty())
        {
            AuthMethod::PublicKey {
                key_path,
                passphrase: params.passphrase.clone(),
            }
        } else {
            let password = params
                .password
                .clone()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    "ad-hoc host requires `password` or `private_key_path`".to_string()
                })?;
            AuthMethod::Password { password }
        };

        let session_id = params
            .session_id
            .clone()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("{username}@{host}:{port}"));

        let mut profile = crate::ios_ssh::ExecProfile::default();
        apply_session_profile_overrides(&mut profile, params);
        if profile.elevate_password.is_none() {
            profile.elevate_password = params.password.clone().filter(|v| !v.is_empty());
        }

        Ok((
            session_id,
            SshConfig {
                host,
                port,
                username,
                auth_method,
                jump: None,
                insecure: params.insecure,
                usb: None,
            },
            profile,
        ))
    }

    async fn open_session(&self, params: OpenSessionParams) -> StdResult<Value, String> {
        if let Some(reference) = params
            .connection
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            let workspace = storage::load_workspace().map_err(|e| e.to_string())?;
            let c = connections::select(&workspace.connections, reference, true)
                .map_err(|e| e.to_string())?;
            if c.protocol.eq_ignore_ascii_case("adb") {
                let target = Target::Adb(format!("{}:{}", c.host, c.port));
                let reused = self
                    .sessions
                    .open(&c.id, target, params.reconnect)
                    .await
                    .map_err(|e| format!("ADB: {e:#}"))?;
                return Ok(
                    json!({"session_id":c.id,"host":c.host,"port":c.port,"protocol":"ADB","reused":reused,"open_sessions":self.sessions.ids().await}),
                );
            }
        }
        let (session_id, config, profile) = self.resolve_open_config(&params)?;
        let host = config.host.clone();
        let port = config.port;
        let username = config.username.clone();
        let ios = profile.ios;
        let elevate = profile.elevate.as_str();

        let reused = self
            .sessions
            .open(&session_id, Target::Ssh(config, profile), params.reconnect)
            .await
            .map_err(|error| format!("failed to open SSH session: {error:#}"))?;

        Ok(json!({
            "session_id": session_id,
            "host": host,
            "port": port,
            "username": username,
            "reused": reused,
            "ios": ios,
            "elevate": elevate,
            "open_sessions": self.sessions.ids().await,
        }))
    }

    async fn session_exec(&self, params: SessionExecParams) -> StdResult<Value, String> {
        let command = params.command.trim();
        if command.is_empty() {
            return Err("`command` must not be empty".to_string());
        }
        let output = self
            .sessions
            .run(&params.session_id, false, |manager| {
                let id = &params.session_id;

                async move { manager.execute_result(id, command).await }
            })
            .await
            .map_err(|error| format!("command failed: {error:#}"))?;
        let mut answer = serde_json::to_value(&output).map_err(|e| e.to_string())?;
        answer["session_id"] = json!(params.session_id);
        answer["output"] = json!(output.stdout);
        answer["success"] = json!(output.success());
        Ok(answer)
    }

    async fn session_read_file(&self, params: SessionReadFileParams) -> StdResult<Value, String> {
        let bytes = self
            .sessions
            .run(&params.session_id, true, |manager| {
                let id = &params.session_id;
                let path = &params.path;
                async move {
                    let path = self.scoped(&manager, id, path, false).await?;
                    manager.read_file_to_memory(id, &path).await
                }
            })
            .await
            .map_err(|error| format!("read failed: {error:#}"))?;

        match String::from_utf8(bytes) {
            Ok(content) => Ok(json!({
                "session_id": params.session_id,
                "path": params.path,
                "encoding": "utf-8",
                "size": content.len(),
                "content": content,
            })),
            Err(binary) => Ok(json!({
                "session_id": params.session_id,
                "path": params.path,
                "encoding": "base64",
                "size": binary.as_bytes().len(),
                "content_base64": base64_encode(binary.as_bytes()),
            })),
        }
    }

    async fn session_write_file(&self, params: SessionWriteFileParams) -> StdResult<Value, String> {
        let data: Vec<u8> = match (&params.content, &params.content_base64) {
            (Some(_), Some(_)) => {
                return Err("provide only one of `content` or `content_base64`".to_string());
            }
            (Some(text), None) => text.clone().into_bytes(),
            (None, Some(encoded)) => base64_decode(encoded)?,
            (None, None) => Vec::new(),
        };

        let written = self
            .sessions
            .run(&params.session_id, false, |manager| {
                let id = &params.session_id;
                let path = &params.path;
                let data = &data;
                async move {
                    let path = self.scoped(&manager, id, path, true).await?;
                    manager.write_file_from_bytes(id, &path, data).await
                }
            })
            .await
            .map_err(|error| format!("write failed: {error:#}"))?;
        Ok(json!({
            "session_id": params.session_id,
            "path": params.path,
            "bytes_written": written,
        }))
    }

    async fn session_list_dir(&self, params: SessionListDirParams) -> StdResult<Value, String> {
        let path = if params.path.trim().is_empty() {
            "."
        } else {
            params.path.trim()
        };
        let entries = self
            .sessions
            .run(&params.session_id, true, |manager| {
                let id = &params.session_id;

                async move {
                    let path = self.scoped(&manager, id, path, false).await?;
                    manager.sftp_list(id, &path).await
                }
            })
            .await
            .map_err(|error| format!("list failed: {error:#}"))?;
        let entries: Vec<Value> = entries
            .iter()
            .map(|entry| {
                json!({
                    "name": entry.name,
                    "kind": if entry.is_symlink {"LINK"} else if entry.is_dir {"DIR"} else {"FILE"},
                    "permissions": entry.permissions,
                    "size": entry.size.to_string(),
                    "modified": entry.modified_unix.to_string(),
                })
            })
            .collect();
        Ok(json!({
            "session_id": params.session_id,
            "path": path,
            "entries": entries,
        }))
    }

    async fn list_sessions(&self) -> StdResult<Value, String> {
        Ok(json!({ "open_sessions": self.sessions.ids().await }))
    }

    async fn close_session(&self, params: CloseSessionParams) -> StdResult<Value, String> {
        let existed = self.sessions.close(&params.session_id).await;
        Ok(json!({
            "session_id": params.session_id,
            "closed": existed,
            "open_sessions": self.sessions.ids().await,
        }))
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthMethod {
    Agent,
    Password,
    #[serde(rename = "publickey")]
    PublicKey,
}

fn default_ssh_port() -> u16 {
    22
}

fn default_folder() -> String {
    "All Connections".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CreateSshConnectionParams {
    /// Display name. Optional when `platform` is set (defaults to host or "iPhone").
    #[serde(default)]
    pub name: String,
    pub host: String,
    /// Optional when `platform=ios` (defaults to `root`) or `platform=android` (`root`).
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// Defaults to `password`. Prefer `publickey` for Android dropbear key auth.
    #[serde(default)]
    pub auth_method: Option<SshAuthMethod>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default = "default_folder")]
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Device preset: `ios`/`iphone` (jailbreak OpenSSH), `android` (dropbear/OpenSSH),
    /// or `adb` (Android Debug Bridge — sets protocol=ADB).
    #[serde(default)]
    pub platform: Option<String>,
    /// Privilege escalation tag for iOS mobile→root: `su` | `sudo` | `none`.
    #[serde(default)]
    pub elevate: Option<String>,
    /// `SSH` (default) or `ADB`. Overrides `platform=adb`.
    #[serde(default)]
    pub protocol: Option<String>,
}

/// Apply iOS / Android OpenSSH (or ADB) presets and build a [`SavedConnection`].
fn build_connection_from_mcp(
    params: CreateSshConnectionParams,
) -> StdResult<SavedConnection, String> {
    let host = params.host.trim().to_string();
    if host.is_empty() {
        return Err("host is required".to_string());
    }

    let platform = params
        .platform
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let is_ios = matches!(platform.as_str(), "ios" | "iphone" | "ipad" | "jailbreak");
    let is_android_ssh = platform == "android";
    let is_adb = platform == "adb"
        || params
            .protocol
            .as_deref()
            .unwrap_or("")
            .eq_ignore_ascii_case("ADB");

    let mut name = params.name.trim().to_string();
    let mut username = params.username.trim().to_string();
    let mut port = params.port;
    let mut folder = params.folder.trim().to_string();
    let mut tags = params.tags;
    let password = params.password.filter(|v| !v.is_empty());
    let private_key_path = params.private_key_path.filter(|v| !v.is_empty());
    let passphrase = params.passphrase.filter(|v| !v.is_empty());
    let mut description = params.description.unwrap_or_default();

    let protocol = if is_adb {
        "ADB".to_string()
    } else {
        "SSH".to_string()
    };

    if is_ios {
        push_tag_unique(&mut tags, "platform:ios");
        if username.is_empty() {
            username = "root".into();
        }
        if name.is_empty() {
            name = "iPhone".into();
        }
        if port == 0 {
            port = 22;
        }
        if folder.is_empty() || folder == "All Connections" {
            folder = "iOS".into();
        }
        if description.is_empty() {
            description = "iOS jailbreak OpenSSH".into();
        }
    } else if is_android_ssh {
        push_tag_unique(&mut tags, "platform:android");
        if username.is_empty() {
            username = "root".into();
        }
        if name.is_empty() {
            name = format!("Android {host}");
        }
        // Common dropbear-over-LAN port when caller left the SSH default.
        if port == 22 && private_key_path.is_some() {
            // keep 22 — many devices use 22; don't force 8022
        }
        if folder.is_empty() || folder == "All Connections" {
            folder = "Android".into();
        }
        if description.is_empty() {
            description = "Android OpenSSH / dropbear".into();
        }
    } else if is_adb {
        if username.is_empty() {
            username = "shell".into();
        }
        if name.is_empty() {
            name = format!("ADB {host}");
        }
        if port == 0 || port == 22 {
            port = 5555;
        }
        if folder.is_empty() || folder == "All Connections" {
            folder = "Android".into();
        }
    }

    if let Some(elevate) = params.elevate.as_deref() {
        let e = elevate.trim().to_ascii_lowercase();
        tags.retain(|t| {
            let l = t.trim().to_ascii_lowercase();
            l != "elevate" && !l.starts_with("elevate:")
        });
        match e.as_str() {
            "su" | "sudo" => push_tag_unique(&mut tags, &format!("elevate:{e}")),
            "none" | "" => {}
            other => {
                return Err(format!("elevate must be none|su|sudo, got '{other}'"));
            }
        }
    }

    if name.is_empty() {
        name = host.clone();
    }
    if username.is_empty() && !is_adb {
        return Err("username is required (or set platform=ios|android for defaults)".into());
    }
    if port == 0 {
        return Err("port must be greater than 0".into());
    }

    let auth_method = match params.auth_method {
        Some(SshAuthMethod::Agent) => "agent".into(),
        Some(SshAuthMethod::PublicKey) => "publickey".into(),
        Some(SshAuthMethod::Password) => "password".into(),
        None if private_key_path.is_some() => "publickey".into(),
        None => "password".into(),
    };

    Ok(SavedConnection {
        id: SavedConnection::new_id(),
        vault_ref: None,
        stored_password: false,
        name,
        host,
        port,
        username,
        protocol,
        folder: if folder.is_empty() {
            "All Connections".into()
        } else {
            folder
        },
        tags,
        description,
        auth_method,
        password,
        private_key_path,
        passphrase,
        status: crate::model::ConnectionStatus::Disconnected,
    })
}

fn push_tag_unique(tags: &mut Vec<String>, tag: &str) {
    let lower = tag.to_ascii_lowercase();
    if !tags
        .iter()
        .any(|t| t.trim().eq_ignore_ascii_case(lower.as_str()))
    {
        tags.push(tag.to_string());
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct UpdateSshConnectionParams {
    pub connection_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub auth_method: Option<SshAuthMethod>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct DeleteSshConnectionParams {
    pub connection_id: String,
    #[serde(default)]
    pub close_open_tabs: bool,
}

/// Open (or reuse) a persistent SSH session. Use a saved `connection` (by id or
/// name) or ad-hoc `host`/`username`. Returns a `session_id` for the other
/// `ssh_session_*` tools.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct OpenSessionParams {
    /// Saved connection id or name to open. Mutually exclusive with `host`.
    #[serde(default)]
    pub connection: Option<String>,
    /// Ad-hoc host (used instead of `connection`).
    #[serde(default)]
    pub host: Option<String>,
    /// Ad-hoc username (required with `host`).
    #[serde(default)]
    pub username: Option<String>,
    /// Ad-hoc port (defaults to 22).
    #[serde(default)]
    pub port: Option<u16>,
    /// Password override (or the password for an ad-hoc password-auth host).
    #[serde(default)]
    pub password: Option<String>,
    /// Private key path override (or the key for an ad-hoc publickey host).
    #[serde(default)]
    pub private_key_path: Option<String>,
    /// Passphrase for an encrypted private key.
    #[serde(default)]
    pub passphrase: Option<String>,
    /// Explicit session id for an ad-hoc target (defaults to user@host:port).
    #[serde(default)]
    pub session_id: Option<String>,
    /// Skip host-key verification (dangerous).
    #[serde(default)]
    pub insecure: bool,
    /// Force a fresh connection even if a session with this id is already open.
    #[serde(default)]
    pub reconnect: bool,
    /// `ios` enables jailbreak PATH wrapping for this session.
    #[serde(default)]
    pub platform: Option<String>,
    /// Privilege escalation: `none` | `su` | `sudo` (for mobile→root on iOS).
    #[serde(default)]
    pub elevate: Option<String>,
}

fn apply_session_profile_overrides(
    profile: &mut crate::ios_ssh::ExecProfile,
    params: &OpenSessionParams,
) {
    if let Some(platform) = params.platform.as_deref() {
        let p = platform.trim().to_ascii_lowercase();
        if p == "ios" || p == "iphone" || p == "ipad" {
            profile.ios = true;
        } else if p == "linux" || p == "windows" || p == "auto" || p == "none" {
            // Explicit non-iOS clears the flag (overrides connection tags).
            if p != "auto" {
                profile.ios = false;
            }
        }
    }
    if let Some(elevate) = params.elevate.as_deref() {
        profile.elevate = crate::ios_ssh::ElevateMethod::parse(elevate);
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionExecParams {
    /// Session id returned by ssh_session_open.
    pub session_id: String,
    /// Command to run on the already-open session.
    pub command: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionReadFileParams {
    pub session_id: String,
    /// Absolute (or remote-relative) path to read.
    pub path: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionWriteFileParams {
    pub session_id: String,
    /// Remote path to create/overwrite.
    pub path: String,
    /// UTF-8 text content. Use this for text files. Mutually exclusive with
    /// `content_base64`.
    #[serde(default)]
    pub content: Option<String>,
    /// Base64-encoded bytes for binary content.
    #[serde(default)]
    pub content_base64: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionListDirParams {
    pub session_id: String,
    /// Remote directory to list (defaults to ".").
    #[serde(default = "default_list_dir")]
    pub path: String,
}

fn default_list_dir() -> String {
    ".".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CloseSessionParams {
    pub session_id: String,
}

#[derive(Clone)]
pub struct RShellMcpServer {
    bridge: Arc<McpBridge>,
    tool_router: ToolRouter<Self>,
}

impl RShellMcpServer {
    pub fn new(bridge: Arc<McpBridge>) -> Self {
        let mut tool_router = Self::tool_router();
        for tool in tool_router.list_all() {
            if !bridge.access.tool(&tool.name) {
                tool_router.remove_route(&tool.name);
            }
        }
        Self {
            bridge,
            tool_router,
        }
    }

    /// Render exactly the enabled tools, without binding a port or loading credentials.
    pub fn tool_catalog() -> Vec<(String, String)> {
        Self::tool_router()
            .list_all()
            .into_iter()
            .map(|tool| {
                (
                    tool.name.into_owned(),
                    tool.description.unwrap_or_default().into_owned(),
                )
            })
            .collect()
    }

    async fn forward(&self, tool: &str, params: Value) -> CallToolResult {
        match self.bridge.invoke(tool, params).await {
            Ok(v) if v["success"] == false => CallToolResult::structured_error(v),
            value => Self::into_result(value.map_err(|e| e.to_string())),
        }
    }

    /// Convert a bridge result into an MCP `CallToolResult`.
    fn into_result(result: StdResult<Value, String>) -> CallToolResult {
        match result {
            Ok(value) => CallToolResult::structured(value),
            Err(error) => {
                CallToolResult::structured_error(json!({ "success": false, "error": error }))
            }
        }
    }
}

#[tool_router]
impl RShellMcpServer {
    #[tool(description = "List saved R-Shell SSH connections without returning credentials")]
    async fn r_shell_ssh_connections_list(&self) -> CallToolResult {
        self.forward("r_shell_ssh_connections_list", json!({}))
            .await
    }

    #[tool(
        description = "Create a saved SSH/ADB connection in Conch (shared local workspace; GUI refreshes live). \
                       Prefer this over editing files. Device presets: platform=ios|iphone (jailbreak OpenSSH → \
                       tags platform:ios, default port 22, folder iOS); platform=android (dropbear/OpenSSH, \
                       folder Android); platform=adb (protocol ADB, port 5555). Optional elevate=su|sudo for \
                       iOS mobile→root. Only host is strictly required when a platform preset is set."
    )]
    async fn r_shell_ssh_connection_create(
        &self,
        Parameters(params): Parameters<CreateSshConnectionParams>,
    ) -> CallToolResult {
        self.forward(
            "r_shell_ssh_connection_create",
            serde_json::to_value(params)
                .unwrap_or_else(|error| json!({ "serialization_error": error.to_string() })),
        )
        .await
    }

    #[tool(
        description = "Update a saved SSH connection and sync metadata to any open terminal tabs"
    )]
    async fn r_shell_ssh_connection_update(
        &self,
        Parameters(params): Parameters<UpdateSshConnectionParams>,
    ) -> CallToolResult {
        self.forward(
            "r_shell_ssh_connection_update",
            serde_json::to_value(params)
                .unwrap_or_else(|error| json!({ "serialization_error": error.to_string() })),
        )
        .await
    }

    #[tool(description = "Delete a saved SSH connection, optionally closing open terminal tabs")]
    async fn r_shell_ssh_connection_delete(
        &self,
        Parameters(params): Parameters<DeleteSshConnectionParams>,
    ) -> CallToolResult {
        self.forward(
            "r_shell_ssh_connection_delete",
            serde_json::to_value(params)
                .unwrap_or_else(|error| json!({ "serialization_error": error.to_string() })),
        )
        .await
    }

    #[tool(description = "List currently open R-Shell SSH terminal tabs")]
    async fn r_shell_ssh_tabs_list(&self) -> CallToolResult {
        self.forward("r_shell_ssh_tabs_list", json!({})).await
    }

    #[tool(
        description = "Open a saved connection by ID or unique name, or a permitted temporary host. Host-key verification is required."
    )]
    async fn ssh_session_open(
        &self,
        Parameters(params): Parameters<OpenSessionParams>,
    ) -> CallToolResult {
        self.forward("ssh_session_open", json!(params)).await
    }
    #[tool(
        description = "Execute on an open SSH session; never automatically replay an unknown outcome."
    )]
    async fn ssh_exec(&self, Parameters(params): Parameters<SessionExecParams>) -> CallToolResult {
        self.forward("ssh_exec", json!(params)).await
    }
    #[tool(description = "Read a bounded file within the authorized remote directory.")]
    async fn ssh_read_file(
        &self,
        Parameters(params): Parameters<SessionReadFileParams>,
    ) -> CallToolResult {
        self.forward("ssh_read_file", json!(params)).await
    }
    #[tool(description = "Create or replace a file under the authorized remote directory.")]
    async fn ssh_write_file(
        &self,
        Parameters(params): Parameters<SessionWriteFileParams>,
    ) -> CallToolResult {
        self.forward("ssh_write_file", json!(params)).await
    }
    #[tool(description = "List a directory under the granted root.")]
    async fn ssh_list_dir(
        &self,
        Parameters(params): Parameters<SessionListDirParams>,
    ) -> CallToolResult {
        self.forward("ssh_list_dir", json!(params)).await
    }
    #[tool(
        description = "Sample structured CPU, memory, volume and network usage on the granted session."
    )]
    async fn ssh_stats(
        &self,
        Parameters(params): Parameters<CloseSessionParams>,
    ) -> CallToolResult {
        self.forward("ssh_stats", json!(params)).await
    }
    #[tool(description = "List open sessions scoped to this client.")]
    async fn ssh_sessions_list(&self) -> CallToolResult {
        self.forward("ssh_sessions_list", json!({})).await
    }
    #[tool(description = "Close an authorized session.")]
    async fn ssh_session_close(
        &self,
        Parameters(params): Parameters<CloseSessionParams>,
    ) -> CallToolResult {
        self.forward("ssh_session_close", json!(params)).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RShellMcpServer {
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        const CURRENT: &[ProtocolVersion] = &[ProtocolVersion::LATEST];
        Cow::Borrowed(match self.bridge.mode {
            McpMode::Compatible => ProtocolVersion::KNOWN_VERSIONS,
            McpMode::Stateless => CURRENT,
        })
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::from_build_env())
            .with_instructions(
                "R-Shell MCP server. Manage saved SSH connections, and open persistent SSH \
                 sessions (ssh_session_open) that stay connected so you can run commands and \
                 read/write remote files repeatedly without reconnecting."
                    .to_string(),
            )
    }
}

pub async fn start_mcp_server(bridge: Arc<McpBridge>) -> anyhow::Result<()> {
    start_mcp_on_port(bridge, MCP_PORT).await
}

pub async fn start_mcp_on_port(bridge: Arc<McpBridge>, port: u16) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    serve_mcp(bridge, listener, CancellationToken::new()).await
}

/// The desktop owns the stop token. Keep the transport on loopback even
/// when the caller supplies an already-bound listener.
async fn authenticate_http(
    axum::extract::State(bridge): axum::extract::State<Arc<McpBridge>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let valid = {
        let mut values = req
            .headers()
            .get_all(axum::http::header::AUTHORIZATION)
            .iter();
        let value = values.next().and_then(|v| v.to_str().ok());
        values.next().is_none() && value.is_some_and(|v| bridge.access.authentic_http(v))
    };
    if !valid {
        return (
            StatusCode::UNAUTHORIZED,
            [(axum::http::header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }
    next.run(req).await
}
pub async fn serve_mcp(
    bridge: Arc<McpBridge>,
    listener: tokio::net::TcpListener,
    cancellation_token: CancellationToken,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        listener.local_addr()?.ip().is_loopback(),
        "MCP requires loopback"
    );
    let strict = bridge.mode == McpMode::Stateless;
    let service_bridge = bridge.clone();

    let service = StreamableHttpService::new(
        move || Ok(RShellMcpServer::new(service_bridge.clone())),
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(!strict)
            .with_stateless_protocol_metadata_required(strict)
            .with_json_response(strict)
            .with_cancellation_token(cancellation_token.child_token()),
    );

    // Layer order (request path):
    //   validate_local_origin → cursor_cors_pna → normalize_mcp_accept → service
    // Origin/Host guard outermost; CORS/PNA next so Cursor's Chromium preflight
    // gets Private-Network headers; Accept rewrite innermost before rmcp.
    let mut router = Router::new().nest_service(MCP_ENDPOINT_PATH, service);
    // Do not synthesize omitted headers in strict mode.
    if !strict {
        router = router.layer(middleware::from_fn(normalize_mcp_accept));
    }
    let router = router
        .layer(middleware::from_fn_with_state(
            bridge.clone(),
            authenticate_http,
        ))
        .layer(middleware::from_fn(cursor_cors_pna))
        .layer(middleware::from_fn(validate_local_origin));

    MCP_SERVER_RUNNING.store(true, Ordering::SeqCst);
    eprintln!(
        "Conch MCP server listening on http://{}{MCP_ENDPOINT_PATH}",
        listener.local_addr()?
    );

    let termination = bridge.clone();
    if let Err(error) = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _=cancellation_token.cancelled()=>{termination.revoke();termination.sweep().await;}
                _=termination.maintain()=>{}
            }
        })
        .await
    {
        MCP_SERVER_RUNNING.store(false, Ordering::SeqCst);
        return Err(error.into());
    }

    MCP_SERVER_RUNNING.store(false, Ordering::SeqCst);
    Ok(())
}

/// Serve the same tool surface over **stdio** JSON-RPC.
///
/// Cursor's Shared MCP process uses Chromium networking for `url:` Streamable
/// HTTP endpoints. On macOS that frequently fails with `net::ERR_FAILED` when
/// talking to loopback (Local Network / Private Network Access), even though
/// `curl` works. Spawning this process as a stdio MCP server sidesteps Chromium
/// entirely — Cursor talks to a child process over pipes.
///
/// Important: do not write anything to stdout except MCP framing (log to stderr).
pub async fn start_mcp_stdio(bridge: Arc<McpBridge>) -> anyhow::Result<()> {
    use rmcp::{ServiceExt, transport::stdio};

    anyhow::ensure!(
        !bridge.access.token_only,
        "HTTP bearer authorization required"
    );
    let server = RShellMcpServer::new(bridge.clone());
    let running = server.serve(stdio()).await?;
    tokio::select! {
        _=bridge.maintain()=>{},
        result=running.waiting()=>{result?;bridge.revoke();bridge.sweep().await;}
    }
    Ok(())
}

#[allow(dead_code)]
pub fn server_running() -> bool {
    MCP_SERVER_RUNNING.load(Ordering::SeqCst)
}

/// rmcp Streamable-HTTP rejects POST unless `Accept` contains BOTH
/// `application/json` and `text/event-stream`. Cursor (and some other MCP
/// clients) only send one of them — or omit Accept entirely — which surfaces
/// as tool discovery failure (`406 Not Acceptable`). Rewrite incomplete
/// Accept headers so those clients can connect, while still letting complete
/// headers through unchanged.
fn accept_needs_rewrite(accept: &str) -> bool {
    let has_json = accept.contains("application/json");
    let has_sse = accept.contains("text/event-stream");
    !(has_json && has_sse)
}

async fn normalize_mcp_accept(mut request: Request<Body>, next: Next) -> Response {
    const REQUIRED: &str = "application/json, text/event-stream";
    let accept = request
        .headers()
        .get(ACCEPT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if accept_needs_rewrite(accept)
        && let Ok(value) = HeaderValue::from_str(REQUIRED)
    {
        request.headers_mut().insert(ACCEPT, value);
    }
    next.run(request).await
}

/// Cursor's Shared MCP process uses Chromium networking. Requests to loopback
/// from a desktop `vscode-file://` / `cursor://` Origin trigger Chrome's
/// **Private Network Access** preflight (`OPTIONS` +
/// `Access-Control-Request-Private-Network: true`). Without a matching
/// `Access-Control-Allow-Private-Network: true` response, Chromium aborts with
/// `net::ERR_FAILED` before any POST/`initialize` reaches axum — which is
/// exactly what Cursor logs as "MCP HTTP exchange failed".
///
/// This middleware:
/// 1. Answers CORS/PNA preflights with 204 + the required allow headers.
/// 2. Stamps the same CORS/PNA headers on normal responses so follow-up
///    POSTs/GETs also succeed under Chromium.
async fn cursor_cors_pna(request: Request<Body>, next: Next) -> Response {
    let origin = request
        .headers()
        .get(ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    if request.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        apply_cors_pna_headers(response.headers_mut(), origin.as_deref());
        return response;
    }

    let mut response = next.run(request).await;
    apply_cors_pna_headers(response.headers_mut(), origin.as_deref());
    response
}

fn apply_cors_pna_headers(headers: &mut axum::http::HeaderMap, origin: Option<&str>) {
    // Reflect an already-validated Origin (guard sits outside this layer). When
    // Origin is absent (CLI / curl), skip ACAO — those clients do not need CORS.
    if let Some(origin) = origin
        && let Ok(value) = HeaderValue::from_str(origin)
    {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }

    headers.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "authorization, content-type, accept, mcp-session-id, mcp-protocol-version, mcp-method, mcp-name, last-event-id",
        ),
    );
    headers.insert(
        HeaderName::from_static("access-control-expose-headers"),
        HeaderValue::from_static("mcp-session-id, mcp-protocol-version"),
    );
    // Chrome Private Network Access (PNA) / Local Network Access.
    headers.insert(
        HeaderName::from_static("access-control-allow-private-network"),
        HeaderValue::from_static("true"),
    );
    headers.insert(
        HeaderName::from_static("access-control-allow-local-network"),
        HeaderValue::from_static("true"),
    );
}

/// Guard the MCP endpoint against cross-origin and DNS-rebinding access.
///
/// The server binds to loopback, but a malicious web page (or a hostname that
/// resolves to 127.0.0.1) could still try to reach it from the user's browser.
/// We therefore require BOTH:
///
/// 1. The `Host` header to be a loopback host (`127.0.0.1` / `localhost` /
///    `[::1]`). This blocks DNS-rebinding, where an attacker domain resolves to
///    127.0.0.1 — the browser sends the attacker's hostname in `Host`.
/// 2. If an `Origin` header is present, it must be a loopback origin. A missing
///    `Origin` is allowed only because non-browser MCP clients omit it; browser
///    `fetch`/XHR always attach one (including the literal `null`, which is
///    rejected).
async fn validate_local_origin(request: Request<Body>, next: Next) -> Response {
    // 1. Host header must be loopback (defeats DNS rebinding).
    let host_ok = request
        .headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .map(is_loopback_host_header)
        .unwrap_or(false);
    if !host_ok {
        return StatusCode::FORBIDDEN.into_response();
    }

    // 2. If Origin is present it must be loopback. `null` and cross-site are out.
    if let Some(origin) = request.headers().get(ORIGIN).and_then(|v| v.to_str().ok())
        && !is_allowed_local_origin(origin)
    {
        return StatusCode::FORBIDDEN.into_response();
    }

    next.run(request).await
}

/// True if `value` is the host portion of a loopback address. Accepts an
/// optional port (`127.0.0.1:9123`) and bracketed IPv6 (`[::1]:9123`).
fn is_loopback_host(value: &str) -> bool {
    let host = if let Some(rest) = value.strip_prefix('[') {
        // [::1] or [::1]:port
        match rest.split_once(']') {
            Some((inner, _)) => inner,
            None => return false,
        }
    } else if let Some((h, _port)) = value.rsplit_once(':') {
        // host:port — but only strip when the remainder isn't itself IPv6.
        if h.contains(':') { value } else { h }
    } else {
        value
    };

    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Validate the `Host` request header.
fn is_loopback_host_header(host: &str) -> bool {
    is_loopback_host(host)
}

/// Validate an `Origin` header value.
///
/// Allowed:
/// - http(s) loopback origins (`http://127.0.0.1`, `http://localhost`, …)
/// - desktop IDE schemes used by Cursor / VS Code Streamable-HTTP clients
///   (`vscode-file://`, `vscode-webview://`, `cursor://`)
///
/// The literal `null` and any non-loopback http(s) host are rejected. Combined
/// with the loopback `Host` check this still blocks DNS-rebinding from the web.
fn is_allowed_local_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return false;
    }

    // Cursor / VS Code desktop MCP clients send app-scheme Origins that are not
    // parseable as http URIs (or have empty hosts). Allow those explicitly.
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("vscode-file:")
        || lower.starts_with("vscode-webview:")
        || lower.starts_with("cursor:")
    {
        return true;
    }

    let Ok(uri) = trimmed.parse::<axum::http::Uri>() else {
        return false;
    };

    let scheme_allowed = matches!(uri.scheme_str(), Some("http" | "https"));
    // `Uri::host()` returns the IPv6 literal with brackets, e.g. `[::1]`.
    let host_allowed = matches!(
        uri.host(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    );

    scheme_allowed && host_allowed
}

fn parse_params<T: for<'de> Deserialize<'de>>(value: Value) -> StdResult<T, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Minimal standard base64 encoder (with `=` padding). Kept dependency-free so
/// binary file contents can round-trip through MCP JSON responses.
fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(BASE64_ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Minimal standard base64 decoder. Ignores ASCII whitespace; rejects other
/// invalid characters.
fn base64_decode(input: &str) -> StdResult<Vec<u8>, String> {
    fn value_of(byte: u8) -> StdResult<u32, String> {
        match byte {
            b'A'..=b'Z' => Ok((byte - b'A') as u32),
            b'a'..=b'z' => Ok((byte - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((byte - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 character: {byte:#x}")),
        }
    }

    let filtered: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=')
        .collect();

    let mut out = Vec::with_capacity(filtered.len() / 4 * 3);
    for chunk in filtered.chunks(4) {
        if chunk.len() == 1 {
            return Err("invalid base64 length".to_string());
        }
        let mut buffer = 0u32;
        for &byte in chunk {
            buffer = (buffer << 6) | value_of(byte)?;
        }
        // Left-align the bits we actually have.
        buffer <<= 6 * (4 - chunk.len());

        out.push(((buffer >> 16) & 0xff) as u8);
        if chunk.len() >= 3 {
            out.push(((buffer >> 8) & 0xff) as u8);
        }
        if chunk.len() >= 4 {
            out.push((buffer & 0xff) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_rewrite_detects_incomplete_headers() {
        assert!(accept_needs_rewrite(""));
        assert!(accept_needs_rewrite("application/json"));
        assert!(accept_needs_rewrite("text/event-stream"));
        assert!(accept_needs_rewrite("*/*"));
        assert!(!accept_needs_rewrite("application/json, text/event-stream"));
        assert!(!accept_needs_rewrite(
            "text/event-stream, application/json;q=0.9"
        ));
    }

    #[test]
    fn allows_local_origins() {
        assert!(is_allowed_local_origin("http://127.0.0.1:1420"));
        assert!(is_allowed_local_origin("http://localhost:1420"));
        assert!(is_allowed_local_origin("http://[::1]:1420"));
        // Cursor / VS Code desktop MCP clients.
        assert!(is_allowed_local_origin("vscode-file://vscode-app"));
        assert!(is_allowed_local_origin("vscode-webview://abcdef"));
        assert!(is_allowed_local_origin("cursor://anysphere.cursor-mcp"));
    }

    #[test]
    fn rejects_non_local_origins() {
        assert!(!is_allowed_local_origin("https://example.com"));
        assert!(!is_allowed_local_origin("http://192.168.1.10:1420"));
        assert!(!is_allowed_local_origin("http://127.0.0.1.evil.test"));
        assert!(!is_allowed_local_origin("http://localhost.evil.test"));
    }

    #[test]
    fn rejects_null_origin() {
        // `null` is sent by sandboxed iframes / file:// pages and must be denied.
        assert!(!is_allowed_local_origin("null"));
    }

    #[test]
    fn cors_pna_headers_reflect_allowed_origin() {
        let mut headers = axum::http::HeaderMap::new();
        apply_cors_pna_headers(&mut headers, Some("vscode-file://vscode-app"));
        assert_eq!(
            headers
                .get(ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("vscode-file://vscode-app")
        );
        assert_eq!(
            headers
                .get("access-control-allow-private-network")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );
        assert_eq!(
            headers
                .get("access-control-allow-local-network")
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );
    }

    #[test]
    fn ios_platform_preset_fills_defaults() {
        let c = build_connection_from_mcp(CreateSshConnectionParams {
            name: String::new(),
            host: "192.168.0.103".into(),
            username: String::new(),
            port: 22,
            auth_method: None,
            password: Some("123456".into()),
            private_key_path: None,
            passphrase: None,
            folder: "All Connections".into(),
            tags: vec![],
            description: None,
            platform: Some("ios".into()),
            elevate: Some("sudo".into()),
            protocol: None,
        })
        .unwrap();
        assert_eq!(c.name, "iPhone");
        assert_eq!(c.username, "root");
        assert_eq!(c.folder, "iOS");
        assert_eq!(c.protocol, "SSH");
        assert_eq!(c.password.as_deref(), Some("123456"));
        assert!(c.tags.iter().any(|t| t == "platform:ios"));
        assert!(c.tags.iter().any(|t| t == "elevate:sudo"));
    }

    #[test]
    fn android_openssh_preset() {
        let c = build_connection_from_mcp(CreateSshConnectionParams {
            name: "抖音".into(),
            host: "192.168.0.107".into(),
            username: "root".into(),
            port: 8022,
            auth_method: Some(SshAuthMethod::PublicKey),
            password: None,
            private_key_path: Some("/tmp/key".into()),
            passphrase: None,
            folder: "All Connections".into(),
            tags: vec![],
            description: None,
            platform: Some("android".into()),
            elevate: None,
            protocol: None,
        })
        .unwrap();
        assert_eq!(c.protocol, "SSH");
        assert_eq!(c.folder, "Android");
        assert!(c.tags.iter().any(|t| t == "platform:android"));
        assert_eq!(c.auth_method, "publickey");
    }

    #[test]
    fn base64_round_trips() {
        for sample in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            b"\x00\xff\x10\x80binary\xfe",
        ] {
            let encoded = base64_encode(sample);
            let decoded = base64_decode(&encoded).expect("decode");
            assert_eq!(decoded, sample, "round-trip failed for {sample:?}");
        }
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        // Whitespace (incl. newlines) is ignored.
        assert_eq!(base64_decode("Zm9v\n").unwrap(), b"foo");
        assert_eq!(base64_decode("Zm 9v").unwrap(), b"foo");
        // A character outside the alphabet is rejected.
        assert!(base64_decode("Zm9v!").is_err());
        // A single trailing char cannot form a byte.
        assert!(base64_decode("Zm9vY").is_err());
    }

    #[test]
    fn accepts_loopback_host_headers() {
        assert!(is_loopback_host_header("127.0.0.1:9123"));
        assert!(is_loopback_host_header("127.0.0.1"));
        assert!(is_loopback_host_header("localhost:9123"));
        assert!(is_loopback_host_header("localhost"));
        assert!(is_loopback_host_header("[::1]:9123"));
        assert!(is_loopback_host_header("[::1]"));
        assert!(is_loopback_host_header("::1"));
    }

    #[test]
    fn rejects_non_loopback_host_headers() {
        // DNS-rebinding: attacker domain resolving to 127.0.0.1 still sends its
        // own hostname in the Host header.
        assert!(!is_loopback_host_header("attacker.com"));
        assert!(!is_loopback_host_header("attacker.com:9123"));
        assert!(!is_loopback_host_header("192.168.1.10:9123"));
        assert!(!is_loopback_host_header("127.0.0.1.evil.test"));
        assert!(!is_loopback_host_header("localhost.evil.test"));
        assert!(!is_loopback_host_header(""));
    }
}
