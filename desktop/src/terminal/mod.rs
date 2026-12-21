//! Desktop shell adaptation, scoped recall and interactive confirmations.
mod catalog;
mod confirm;
mod history;

use anyhow::{Result, ensure};
pub use catalog::GUIDE;
use r_shell_core::{
    blockexec::{self, BlockOutcome},
    native_backend::NativeConnectionManager,
    storage,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use tokio::sync::Mutex;

type Manager = NativeConnectionManager;
type Probes = HashMap<String, (Weak<Manager>, &'static str)>;

#[derive(Default)]
pub struct Terminal {
    pub gate: confirm::Confirmations,
    shells: Mutex<Probes>,
    history: Mutex<()>,
}

fn local_platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn params() -> Value {
    json!({"guide":GUIDE, "local":local_platform()})
}

/// Supply ll only for a standalone first word; don't replace strings, filenames,
/// existing executables/functions or shell configuration on the remote machine.
fn adapt(cmd: &str, platform: &str) -> String {
    if !cmd.trim_start().strip_prefix("ll").is_some_and(|s| {
        s.is_empty() || s.starts_with(|c: char| c.is_whitespace() || ";&|<>".contains(c))
    }) {
        return cmd.to_owned();
    }
    if platform == "windows" {
        format!(
            "if (-not (Get-Command ll -ErrorAction SilentlyContinue)) {{ function ll {{ Get-ChildItem -Force @args }} }}; {cmd}"
        )
    } else {
        format!(
            "if ! command -v ll >/dev/null 2>&1; then ll() {{ command ls -la \"$@\"; }}; fi; {cmd}"
        )
    }
}

fn detect(output: &str) -> &'static str {
    match output.lines().next().unwrap_or("").trim() {
        "Darwin"
            if output.lines().any(|s| {
                s.starts_with("iPhone")
                    || s.starts_with("iPad")
                    || s.starts_with("iPod")
                    || s == "ios"
            }) =>
        {
            "ios"
        }
        "Darwin" => "macos",
        "Linux" if output.lines().any(|s| s == "android") => "android",
        "Linux" => "linux",
        _ => "posix",
    }
}

impl Terminal {
    pub async fn forget_shell(&self, id: &str) {
        self.shells.lock().await.remove(id);
    }

    /// The existing harmless marker probe also identifies the platform.
    /// A reconnected manager is a different generation; don't inherit its shell.
    pub async fn platform(&self, m: &Arc<Manager>, id: &str) -> Result<&'static str> {
        if let Some((old, p)) = self.shells.lock().await.get(id)
            && old.ptr_eq(&Arc::downgrade(m))
        {
            return Ok(*p);
        }
        let probe = "uname -s 2>/dev/null; uname -m 2>/dev/null; if test -d /system/bin; then echo android; elif test -d /System/Library/CoreServices/SpringBoard.app; then echo ios; fi";
        let result = m
            .execute_command_raw(id, &blockexec::wrap_posix("", probe))
            .await;
        let posix = match result {
            Ok(raw) => Some(blockexec::parse_outcome(&raw, "")),
            Err(e) if e.to_string().starts_with("Command failed with code: Some(") => None,
            Err(e) => return Err(e),
        };
        let platform = if let Some(out) = posix.filter(|o| o.had_marker) {
            detect(&out.body)
        } else {
            let raw = m
                .execute_command_raw(id, &blockexec::wrap_powershell("", ""))
                .await?;
            ensure!(
                blockexec::parse_outcome(&raw, "").had_marker,
                "无法识别远端 Shell"
            );
            "windows"
        };
        self.shells
            .lock()
            .await
            .insert(id.to_owned(), (Arc::downgrade(m), platform));
        Ok(platform)
    }

    async fn history(&self, id: &str, edit: history::Edit<'_>) -> Result<Value> {
        let _lock = self.history.lock().await;
        let path = storage::workspace_path()?.with_file_name("terminal-history.json");
        let entries = history::access(&path, id, edit)?;
        Ok(serde_json::to_value(entries)?)
    }

    pub async fn recall(&self, id: &str, clear: bool) -> Result<Value> {
        self.history(
            id,
            if clear {
                history::Edit::Clear
            } else {
                history::Edit::Read
            },
        )
        .await
    }

    async fn finish(&self, id: &str, cmd: &str, platform: &str, out: BlockOutcome) -> Value {
        let missing = out.exit_code == 127
            || (out.exit_code != 0 && out.body.contains("CommandNotFoundException"));
        let mut response = json!({
            "body":out.body, "code":out.exit_code, "cwd":out.cwd, "platform":platform,
            "missing":missing, "correction":if missing {catalog::correction(cmd)} else {None},
        });
        // A failed history write must never turn a successful command into a
        // retryable error or discard its stdout / working directory.
        if out.exit_code == 0 && history::safe(cmd.trim_end()) {
            match self
                .history(id, history::Edit::Remember(cmd.trim_end()))
                .await
            {
                Ok(history) => response["history"] = history,
                Err(_) => response["historyWarning"] = json!(true),
            }
        }
        response
    }

    pub async fn local(&self, cmd: &str, cwd: &str) -> Result<Value> {
        let platform = local_platform();
        let outcome = blockexec::run_local(cwd, &adapt(cmd, platform)).await?;
        Ok(self.finish("", cmd, platform, outcome).await)
    }

    pub async fn remote(&self, m: Arc<Manager>, id: &str, cmd: &str, cwd: &str) -> Result<Value> {
        let platform = self.platform(&m, id).await?;
        let adapted = adapt(cmd, platform);
        let wrapped = if platform == "windows" {
            blockexec::wrap_powershell(cwd, &adapted)
        } else {
            blockexec::wrap_posix(cwd, &adapted)
        };
        let raw = m.execute_command(id, &wrapped).await?;
        Ok(self
            .finish(id, cmd, platform, blockexec::parse_outcome(&raw, cwd))
            .await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles_and_alias_boundaries() {
        assert_eq!(detect("Darwin\niPhone10,3\n"), "ios");
        assert_eq!(detect("Linux\naarch64\nandroid\n"), "android");
        assert_eq!(detect("Darwin\narm64\n"), "macos");
        assert_eq!(detect("Linux\nx86_64\n"), "linux");
        assert_eq!(adapt("echo ll", "linux"), "echo ll");
        assert_eq!(adapt("llama", "ios"), "llama");
        assert!(adapt("ll; pwd", "ios").contains("ls -la"));
        assert!(adapt("ll", "windows").contains("Get-ChildItem -Force"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ll_works_on_a_plain_noninteractive_shell_and_respects_existing_ll() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".fixture file"), "demo").unwrap();
        for (pre, expected) in [
            ("", ".fixture file"),
            ("ll() { echo original; }; ", "original"),
        ] {
            let line = format!("{pre}{}", adapt("ll .", "ios"));
            let raw = tokio::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(blockexec::wrap_posix(dir.path().to_str().unwrap(), &line))
                .output()
                .await
                .unwrap();
            let out = blockexec::parse_outcome(&String::from_utf8(raw.stdout).unwrap(), "");
            assert_eq!(out.exit_code, 0);
            assert!(out.body.contains(expected), "{:?}", out.body);
        }
    }
}
