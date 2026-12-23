//! A single authorization path shared by HTTP + stdio, including management tools.
use super::{McpBridge, access, connections, parse_params, storage};
use crate::native_backend::NativeConnectionManager;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl McpBridge {
    pub(super) async fn scoped(
        &self,
        m: &NativeConnectionManager,
        id: &str,
        path: &str,
        write: bool,
    ) -> Result<String> {
        let root = self
            .grant()
            .root
            .as_deref()
            .context("remote file access disabled")?;
        // Full MCP follows the server's working directory for relative names.
        let absolute;
        let path = if self.access.token_only && !path.starts_with('/') {
            let cwd = m.sftp_realpath(id, ".").await?;
            absolute = if path == "." {
                cwd
            } else {
                format!("{}/{}", cwd.trim_end_matches('/'), path)
            };
            absolute.as_str()
        } else if path == "." {
            root
        } else {
            path
        };
        ensure!(access::inside(root, path), "path outside grant");
        let base = m.sftp_realpath(id, root).await?;
        let resolved = if write {
            let (parent, name) = path.rsplit_once('/').context("missing parent")?;
            ensure!(
                !name.is_empty() && !name.contains(':') && path != root,
                "invalid file name"
            );
            let dir = m
                .sftp_realpath(id, if parent.is_empty() { "/" } else { parent })
                .await?;
            format!("{}/{}", dir.trim_end_matches('/'), name)
        } else {
            m.sftp_realpath(id, path).await?
        };
        ensure!(
            access::inside(&base, &resolved),
            "resolved path outside grant"
        );
        self.access.check(id)?;
        Ok(resolved)
    }

    pub(super) async fn sweep(&self) {
        for id in self.sessions.snapshot().await.keys() {
            if self.access.check(id).is_err() {
                self.sessions.close(id).await;
                self.access.forget(id);
            }
        }
    }

    pub(super) async fn guarded(&self, tool: &str, mut args: Value) -> Result<Value> {
        ensure!(
            self.active() && self.access.tool(tool),
            "tool is not authorized for this client"
        );
        let mut id = args["session_id"]
            .as_str()
            .or_else(|| args["connection_id"].as_str())
            .unwrap_or_default()
            .to_string();
        let mut temporary = false;
        if tool == "ssh_session_open" {
            ensure!(args["insecure"] != true, "MCP requires verified host keys");
            if let Some(reference) = args["connection"].as_str().filter(|v| !v.trim().is_empty()) {
                let w = storage::load_workspace()?;
                let saved = connections::select(&w.connections, reference.trim(), true)?;
                ensure!(self.access.allowed(&w, saved), "target outside grant");
                ensure!(
                    [
                        "host",
                        "port",
                        "username",
                        "session_id",
                        "password",
                        "private_key_path",
                        "passphrase",
                        "elevate",
                        "platform"
                    ]
                    .iter()
                    .all(|k| args[*k].is_null()
                        || (self.access.token_only && matches!(*k, "password" | "passphrase"))),
                    "saved target overrides are disabled"
                );
                id = saved.id.clone();
                args["connection"] = json!(id);
            } else {
                ensure!(
                    self.grant().adhoc
                        && args["private_key_path"].is_null()
                        && args["elevate"].is_null(),
                    "ad-hoc target not authorized"
                );
                temporary = true;
                id = format!("adhoc-{}", uuid::Uuid::new_v4());
                args["session_id"] = json!(id);
            }
        }
        let mutating = tool.starts_with("r_shell_ssh_connection_");
        let target_required = matches!(
            tool,
            "ssh_exec"
                | "ssh_read_file"
                | "ssh_list_dir"
                | "ssh_write_file"
                | "ssh_stats"
                | "ssh_session_close"
                | "r_shell_ssh_connection_update"
                | "r_shell_ssh_connection_delete"
        );
        if target_required {
            ensure!(!id.is_empty(), "missing target");
        }
        if !temporary && !id.is_empty() {
            self.access.check(&id)?;
        }
        if temporary || mutating || matches!(tool, "ssh_exec" | "ssh_write_file") {
            let summary = match tool {
                "ssh_exec" => {
                    ensure!(
                        args["command"].as_str().is_some_and(|s| s.len() <= 8192),
                        "command too large"
                    );
                    json!({"id":id,"command":args["command"]})
                }
                "ssh_write_file" => {
                    let value = args["content"]
                        .as_str()
                        .or_else(|| args["content_base64"].as_str())
                        .context("missing content")?;
                    ensure!(value.len() <= 4 * 1024 * 1024, "write too large");
                    json!({"id":id,"path":args["path"],"encoded_bytes":value.len(),"sha256":format!("{:x}",Sha256::digest(value.as_bytes()))})
                }
                _ => {
                    let mut preview = args.clone();
                    for key in ["password", "passphrase", "private_key_path"] {
                        if !preview[key].is_null() {
                            preview[key] = json!("[credential supplied]");
                        }
                    }
                    ensure!(preview.to_string().len() <= 4096, "request too large");
                    preview
                }
            };
            if !self.access.token_only {
                self.access.audit(tool, &id, "requested")?;
                self.access.confirm(tool, summary).await?;
                self.access.audit(tool, &id, "approved")?;
            } else {
                self.access.audit(tool, &id, "authenticated")?;
            }
            if !temporary && !id.is_empty() {
                self.access.check(&id)?;
            }
        }
        ensure!(self.active(), "grant expired");
        let parse = |e: String| anyhow::anyhow!(e);
        let result = match tool {
            "ssh_session_open" => self.open_session(parse_params(args).map_err(parse)?).await,
            "ssh_exec" => self.session_exec(parse_params(args).map_err(parse)?).await,
            "ssh_read_file" => {
                self.session_read_file(parse_params(args).map_err(parse)?)
                    .await
            }
            "ssh_write_file" => {
                self.session_write_file(parse_params(args).map_err(parse)?)
                    .await
            }
            "ssh_list_dir" => {
                self.session_list_dir(parse_params(args).map_err(parse)?)
                    .await
            }
            "ssh_session_close" => self.close_session(parse_params(args).map_err(parse)?).await,
            "ssh_sessions_list" => {
                self.sweep().await;
                self.list_sessions().await
            }
            "ssh_stats" => {
                let sid = id.as_str();
                let stats = self
                    .sessions
                    .run(sid, true, |m| async move { m.sample_stats(sid).await })
                    .await?;
                Ok(json!({"session_id":id,"stats":stats}))
            }
            _ => self.dispatch(tool, args),
        }
        .map_err(parse)?;
        if temporary {
            self.access.remember(id.clone());
        }
        if mutating && !id.is_empty() {
            self.sessions.close(&id).await;
            self.access.forget(&id);
        }
        if tool == "ssh_session_close" {
            self.access.forget(&id);
        }
        if tool == "ssh_session_open" && self.access.check(&id).is_err() {
            self.sessions.close(&id).await;
            bail!("grant or target changed during connect");
        }
        Ok(result)
    }

    pub(super) async fn invoke(&self, tool: &str, args: Value) -> Result<Value> {
        let id = args["session_id"]
            .as_str()
            .or_else(|| args["connection_id"].as_str())
            .or_else(|| args["connection"].as_str())
            .unwrap_or("")
            .to_owned();
        let call = self.record(tool, &id, &args);
        let result = tokio::select! {
            _=self.access.revoked.cancelled()=>Err(anyhow::anyhow!("grant revoked")),
            _=self.access.expired()=>Err(anyhow::anyhow!("grant expired")),
            r=self.guarded(tool,args)=>r
        };
        let status = if result.as_ref().is_ok_and(|v| v["success"] != false) {
            "ok"
        } else {
            "failed-or-denied"
        };
        if let Some(call) = call {
            call.finish(&result, self.desktop_token());
        }
        // A post-execution audit failure is never reported as a reason to rerun a write.
        if self.access.audit(tool, &id, status).is_err() {
            eprintln!("MCP audit unavailable");
        }
        result
    }
}
