//! System Git handles the wire protocol; the SSH subprocess only accepts two fixed services.
use crate::{connections, ssh::SshClient};
use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

fn validate_repo(path: &str) -> Result<()> {
    ensure!(
        !path.trim().is_empty()
            && path.len() <= 2048
            && !path.starts_with('-')
            && !path.chars().any(char::is_control)
            && !path.contains(['\\', '\'', '?', '#', '%'])
            && !path.split('/').any(|part| part == ".."),
        "请输入服务器上的仓库路径，不是带密码的 URL"
    );
    ensure!(
        !path.contains("://"),
        "此处只填写仓库路径，服务器和用户来自已选连接"
    );
    Ok(())
}

fn service(verb: &str, repo: &str, request: &str) -> Result<()> {
    validate_repo(repo)?;
    ensure!(
        matches!(verb, "git-upload-pack" | "git-receive-pack"),
        "invalid Git service"
    );
    let args = shlex::split(request).context("invalid Git arguments")?;
    ensure!(
        args.len() == 2 && args[0] == verb && args[1] == repo,
        "Git 服务或路径不匹配"
    );
    Ok(())
}

/// Git runs the current executable through GIT_SSH. Never execute the command string it supplied.
pub fn transport_mode() -> Option<Result<()>> {
    let id = std::env::var("CONCH_GIT_PROFILE").ok()?;
    Some((|| {
        let repo = std::env::var("CONCH_GIT_PATH")?;
        let verb = std::env::var("CONCH_GIT_RPC")?;
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        ensure!(args.len() == 2, "unexpected Git transport parameters");
        service(&verb, &repo, &args[1])?;
        let saved = connections::find(&id)?;
        ensure!(
            args[0] == format!("{}@{}", saved.username, saved.host)
                && saved.port.to_string() == std::env::var("CONCH_GIT_PORT")?,
            "SSH endpoint changed"
        );
        let config = connections::build_ssh_config(&saved, false)?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut ssh = SshClient::new();
                ssh.connect(&config).await?;
                let result = timeout(Duration::from_secs(600), ssh.git_stream(&verb, &repo)).await;
                let _ = ssh.disconnect().await;
                result.context("Git SSH 会话超时")?
            })
    })())
}

async fn bounded(mut stream: impl AsyncRead + Unpin) -> Result<String> {
    let mut buf = [0u8; 8192];
    let mut out = Vec::new();
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let keep = n.min((65536usize).saturating_sub(out.len()));
        out.extend_from_slice(&buf[..keep]);
    }
    let mut output = String::from_utf8_lossy(&out).into_owned();
    if out.len() == 65536 {
        output.push_str("\n…（输出已截断）");
    }
    Ok(output)
}

pub async fn run(
    id: &str,
    action: &str,
    local: &str,
    remote: &str,
    branch: &str,
) -> Result<String> {
    let w = crate::storage::load_workspace()?;
    let c = connections::select(&w.connections, id, false)?;
    ensure!(c.protocol == "SSH", "Git 需要 SSH 连接");
    ensure!(
        !c.username.is_empty()
            && !c.username.starts_with('-')
            && !c.host.starts_with('-')
            && c.username
                .chars()
                .chain(c.host.chars())
                .all(|ch| ch.is_alphanumeric() || "_-.".contains(ch)),
        "该 Git 入口需要主机名或 IPv4 地址和标准 SSH 用户名"
    );
    let target = Path::new(local);
    if action != "refs" {
        ensure!(target.is_absolute(), "请输入本机仓库的绝对路径");
    }
    if action != "status" {
        validate_repo(remote)?;
    }
    if matches!(action, "push" | "pull") {
        ensure!(
            !branch.is_empty()
                && !branch.starts_with(['-', '.'])
                && !branch.ends_with(['.', '/'])
                && !branch.contains("..")
                && !branch.contains("//")
                && branch
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._-/".contains(c)),
            "无效的分支名"
        );
    }
    let url = format!("{}@{}:{}", c.username, c.host, remote);
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("CONCH_MCP_TOKEN")
        .env_remove("CONCH_ACP_TOKEN")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", null)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "ssh")
        .env("GIT_SSH_VARIANT", "simple")
        .env("GIT_SSH", std::env::current_exe()?)
        .env("CONCH_GIT_PROFILE", id)
        .env("CONCH_GIT_PORT", c.port.to_string())
        .env("CONCH_GIT_PATH", remote)
        .env(
            "CONCH_GIT_RPC",
            if action == "push" {
                "git-receive-pack"
            } else {
                "git-upload-pack"
            },
        )
        .args([
            "--no-pager",
            "-c",
            "protocol.version=0",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
            "-c",
        ])
        .arg(format!("core.hooksPath={null}"));
    match action {
        "refs" => {
            cmd.args(["ls-remote", "--symref", "--", &url]);
        }
        "clone" => {
            ensure!(!target.try_exists()?, "克隆目标已存在，请指定新目录");
            cmd.args(["clone", "--no-recurse-submodules", "--", &url])
                .arg(target);
        }
        "status" | "pull" | "push" => {
            ensure!(target.join(".git").exists(), "本机路径不是工作仓库根目录");
            cmd.arg("-C").arg(target);
            match action {
                "status" => {
                    cmd.args(["status", "--short", "--branch"]);
                }
                "pull" => {
                    cmd.args([
                        "pull",
                        "--ff-only",
                        "--no-rebase",
                        "--no-recurse-submodules",
                        "--",
                        &url,
                        branch,
                    ]);
                }
                _ => {
                    cmd.args(["push", "--porcelain", "--no-recurse-submodules", "--", &url])
                        .arg(format!("HEAD:refs/heads/{branch}"));
                }
            }
        }
        _ => bail!("未知 Git 操作"),
    }
    let mut child = cmd
        .spawn()
        .context("无法启动 Git，请检查系统 Git 是否可用")?;
    let out = child.stdout.take().context("Git stdout")?;
    let err = child.stderr.take().context("Git stderr")?;
    let (result, a, b) = timeout(Duration::from_secs(610), async {
        tokio::join!(child.wait(), bounded(out), bounded(err))
    })
    .await
    .context("Git 超时，提交前请先检查服务器结果")?;
    let log = format!("{}\n{}", a?, b?).trim().to_owned();
    ensure!(result?.success(), "Git 操作失败：{log}");
    Ok(if log.is_empty() {
        "操作成功（无输出）".into()
    } else {
        log
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_pins_repository_and_direction() {
        assert!(
            service(
                "git-upload-pack",
                "/srv/one repo",
                "git-upload-pack '/srv/one repo'"
            )
            .is_ok()
        );
        assert!(service("git-upload-pack", "repo", "git-receive-pack 'repo'").is_err());
        assert!(service("git-upload-pack", "repo", "git-upload-pack 'different'").is_err());
        for s in [
            "../repo",
            "remote\nrepo",
            "-config",
            "https://example.invalid/test",
        ] {
            assert!(validate_repo(s).is_err());
        }
    }
}
