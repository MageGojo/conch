//! Versioned, opt-in remote components. No command text is accepted from the UI.
#[cfg(test)]
mod tests;
mod tunnel;
pub use tunnel::FtpSession;

use crate::{
    connections,
    ios_ssh::shell_single_quote as quote,
    model::SavedConnection,
    ssh::{SshClient, SshConfig},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{net::Ipv6Addr, time::Duration};

mod bundle;
pub(crate) use bundle::launch;

fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub endpoint: String,
    pub state: String,
    pub detail: String,
    pub commands: Vec<(String, String)>,
    pub steps: Vec<String>,
    pub approval: Option<String>,
    pub install: Option<String>,
    pub uninstall: Option<String>,
    pub removal: Option<String>,
    pub platform: String,
    pub bytes: usize,
    pub sha: String,
    #[serde(skip)]
    arch: &'static str,
}

pub struct Service<'a> {
    profile: &'a SavedConnection,
    kind: &'a str,
    repo: &'a str,
}

fn normal(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}
impl<'a> Service<'a> {
    pub fn new(profile: &'a SavedConnection, kind: &'a str, repo: &'a str) -> Result<Self> {
        ensure!(
            profile.port > 0
                && normal(&profile.username)
                && (normal(&profile.host) || profile.host.parse::<Ipv6Addr>().is_ok())
                && !profile.id.is_empty()
                && !profile.id.chars().any(char::is_control),
            "请检查主机名、用户名和端口"
        );
        ensure!(
            match profile.protocol.as_str() {
                "SSH" => matches!(kind, "ssh" | "git" | "sftp" | "ftp"),
                "FTP" => kind == "ftp",
                "FTPS" => kind == "ftps",
                _ => false,
            },
            "协议与已保存的连接不匹配"
        );
        if !repo.is_empty() {
            ensure!(
                kind == "git"
                    && repo.len() <= 512
                    && repo
                        .trim_start_matches('/')
                        .split('/')
                        .all(|part| normal(part) && !part.starts_with('.') && !part.contains(".."))
                    && !repo.starts_with("//"),
                "请输入仓库路径，不包含主机名、凭据或特殊符号"
            );
        }
        Ok(Self {
            profile,
            kind,
            repo,
        })
    }

    fn base(&self) -> String {
        let suffix = if self.repo.is_empty() {
            String::new()
        } else {
            format!(" --repo {}", quote(self.repo))
        };
        format!(
            "r-shell service -c={} {}{}",
            quote(&self.profile.id),
            self.kind,
            suffix
        )
    }

    pub fn commands(&self) -> Report {
        let p = self.profile;
        let port = p.port;
        let id = quote(&p.id);
        let host = if p.host.contains(':') {
            format!("[{}]", p.host)
        } else {
            p.host.clone()
        };
        let at = quote(&format!("{}@{}", p.username, host));
        let mut commands = Vec::new();
        let mut add = |name: &str, cmd: String| commands.push((name.to_owned(), cmd));
        let direct = !p.tags.iter().any(|t| t.starts_with("jump:"));
        let detail = match self.kind {
            _ if p.is_ftp() => {
                add("已保存的连接", format!("r-shell ls -c={id}"));
                let tls = if p.protocol == "FTPS" {
                    " --ssl-reqd"
                } else {
                    ""
                };
                add(
                    "列目录 · 交互输入 FTP 口令",
                    format!(
                        "curl{tls} --user {} 'ftp://{host}:{port}/'",
                        quote(&p.username)
                    ),
                );
                "此连接只提供文件操作。安装远端组件需选择同一台服务器的 SSH 连接。"
            }
            "ssh" => {
                add("已保存的连接", format!("r-shell shell -c={id}"));
                if direct {
                    add(
                        "系统终端",
                        format!(
                            "ssh -p {port} {}",
                            quote(&format!("{}@{}", p.username, p.host))
                        ),
                    );
                }
                "SSH 是安装通道，需已可登录。查看命令不会连接服务器。"
            }
            "sftp" => {
                add("列出远端文件", format!("r-shell ls -c={id}"));
                if direct {
                    add("系统 SFTP", format!("sftp -P {port} {at}"));
                }
                "优先使用现有 SSH 子系统。缺少时可部署独立组件，不重启 SSH。"
            }
            "git" => {
                if self.repo.is_empty() {
                    add(
                        "检查远端 Git",
                        format!("r-shell exec -c={id} -- git --version"),
                    );
                } else {
                    add(
                        "查看分支",
                        format!("r-shell git -c={id} refs --remote {}", quote(self.repo)),
                    );
                    if direct {
                        add(
                            "克隆到当前目录",
                            format!(
                                "git clone --config 'core.sshCommand=ssh -p {port}' -- {}",
                                quote(&format!("{}@{}:{}", p.username, host, self.repo))
                            ),
                        );
                    }
                }
                "复用 SSH。留空仅检查 Git；填写 project.git 可在远端主目录创建新裸仓库。"
            }
            _ => {
                add(
                    "启动临时隧道 · 另设本次 FTP 口令",
                    format!("{} --start", self.base()),
                );
                add(
                    "另开终端 · 输入同一临时口令",
                    "curl --user conch 'ftp://127.0.0.1:2121/'".into(),
                );
                "使用普通 SSH 账号。仅转发回环端口 2121–2125；目录 ~/Conch-FTP，按 Ctrl+C 停止。"
            }
        };
        Report {
            endpoint: format!("{}@{}:{port}", p.username, host),
            state: "preview".into(),
            detail: detail.into(),
            commands,
            steps: Vec::new(),
            approval: None,
            install: None,
            uninstall: None,
            removal: None,
            platform: String::new(),
            bytes: 0,
            sha: String::new(),
            arch: "",
        }
    }

    fn ticket(
        &self,
        config: &SshConfig,
        action: &str,
        asset: Option<bundle::Image>,
    ) -> Result<String> {
        let mut route = Vec::new();
        let mut hop = Some(config);
        while let Some(s) = hop {
            route.push((&s.username, &s.host, s.port));
            hop = s.jump.as_deref();
        }
        Ok(hash(serde_json::to_vec(&(
            &self.profile.id,
            route,
            self.kind,
            self.repo,
            action,
            asset.map(|a| (a.arch, a.sha)),
            bundle::VERSION,
        ))?))
    }

    fn plan(
        &self,
        state: &str,
        config: &SshConfig,
        asset: Option<bundle::Image>,
        managed: bool,
    ) -> Result<Report> {
        let mut report = self.commands();
        report.state = state.into();
        if let Some(img) = asset {
            report.arch = img.arch;
            report.platform = format!("Linux / {}", img.arch);
            report.sha = img.sha.to_string();
            report.bytes = img.bytes.len();
        }
        let program = format!(".conch-services-v2/{}/server", self.kind);
        if managed {
            ensure!(asset.is_some(), "内置版本未知");
            let key = self.ticket(config, "remove", asset)?;
            report.uninstall = Some(format!("{} --uninstall {key}", self.base()));
            report.removal = Some(key);
            for (_, command) in &mut report.commands {
                if self.kind == "sftp" && command.starts_with("sftp ") {
                    *command = command.replacen("sftp ", &format!("sftp -s ./{program} "), 1);
                } else if self.kind == "git" && command.starts_with("git clone ") {
                    let up = format!("{program} upload-pack");
                    let recv = format!("{program} receive-pack");
                    *command=command.replacen("git clone ",&format!("git clone -u '{up}' --config 'remote.origin.uploadpack={up}' --config 'remote.origin.receivepack={recv}' "),1);
                } else if self.kind == "git" && self.repo.is_empty() {
                    *command = format!(
                        "r-shell exec -c={} -- ./{program} --version",
                        quote(&self.profile.id)
                    );
                }
            }
        }
        report.detail = match state {
            "ready" if asset.is_some() => {
                report.steps.push(format!(
                    "可选：上传独立 {} 到 ~/{program}，不替换系统程序",
                    self.kind
                ));
                "系统服务已可用。也可以部署内置版，卸载后恢复使用系统服务。"
            }
            "ready" => "系统已有可用服务，无需部署。",
            "installed" => "已验证内置服务端。卸载仅移除本组件，保留文件及仓库。",
            "missing" => "指定的仓库不存在。新建仅支持主目录下的 name.git。",
            "root" => "临时 FTP 需要普通 SSH 账号，不能使用 root。",
            "unsupported" => {
                "内置版支持 Linux x86_64 和 ARM64，需要 SSH 命令通道、可执行的主目录和 sha256sum。"
            }
            "conflict" => "发现不同版本、文件或目录权限冲突。未覆盖，也不会删除。",
            "deploy" => {
                let img = asset.context("缺少适配的内置服务端")?;
                ensure!(!managed, "组件已存在");
                report.steps.push(format!(
                    "通过 SSH 上传 {} v{} → ~/{program}（{:.1} MiB）",
                    self.kind,
                    bundle::VERSION,
                    img.bytes.len() as f64 / 1048576.0
                ));
                "上传所选的独立程序，校验后按需运行。远端不下载软件，不需要 sudo。"
            }
            "create" => {
                ensure!(
                    self.kind == "git"
                        && normal(self.repo)
                        && self.repo.len() <= 96
                        && self.repo.ends_with(".git"),
                    "只允许在主目录新建 name.git 裸仓库"
                );
                report
                    .steps
                    .push(format!("创建 ~/{}，默认分支 main", self.repo));
                "不会覆盖已有目录。卸载程序不会删除仓库。"
            }
            _ => bail!("未知组件状态"),
        }
        .into();
        if !report.steps.is_empty() {
            let key = self.ticket(config, state, asset)?;
            report.install = Some(format!("{} --install {key}", self.base()));
            report.approval = Some(key);
        }
        Ok(report)
    }

    async fn inspect(&self, ssh: &SshClient, cfg: &SshConfig) -> Result<Report> {
        // No service deployment credentials are required beyond a verified SSH login.
        let probe = ssh
            .execute_command_timeout("uname -sm", Duration::from_secs(12))
            .await;
        let image = probe
            .as_deref()
            .ok()
            .and_then(bundle::architecture)
            .and_then(|a| bundle::image(self.kind, a));
        let plan = |state, owned| self.plan(state, cfg, image, owned);
        let mut owned = false;
        let mut native = false;
        if let Some(img) = image {
            // Only literal enum-derived paths. Reject symlinks, partial installs and unknown bytes.
            let dir = format!("$HOME/.conch-services-v2/{}", self.kind);
            let query = format!(
                r#"d="{dir}"; if test -L "$HOME/.conch-services-v2" || test -L "$d" || test -L "$d/server"; then echo conflict; elif ! command -v sha256sum >/dev/null; then echo unsupported; elif test -f "$d/server"; then sha256sum < "$d/server"; elif test -e "$d"; then echo conflict; else echo absent; fi"#
            );
            let status = ssh.execute_command(&query).await?;
            match status.split_whitespace().next() {
                Some("absent") => {}
                Some("unsupported") => return plan("unsupported", false),
                Some(sha) if sha == img.sha => {
                    let check = ssh
                        .execute_command(&format!("{} --check", launch(self.kind)))
                        .await;
                    let expected = format!("conch:{}:{}:{}", self.kind, bundle::VERSION, img.sha);
                    if !check.is_ok_and(|s| s.trim() == expected) {
                        return plan("conflict", false);
                    }
                    owned = true;
                }
                _ => return plan("conflict", false),
            }
        }
        match self.kind {
            "sftp" => {
                if let Some(session) = ssh.negotiate_sftp(owned).await? {
                    let _ = session.close().await;
                    native = !owned;
                }
            }
            "ftp" => {
                if !owned && ssh.execute_command("id -u").await?.trim() == "0" {
                    return plan("root", false);
                }
            }
            "git" => {
                native=!owned && ssh.execute_command("command -v git-upload-pack >/dev/null && command -v git-receive-pack >/dev/null && git --version").await.is_ok();
                if (owned || native) && !self.repo.is_empty() {
                    let repo = quote(self.repo);
                    let command = if owned {
                        format!("{} status {repo}", launch("git"))
                    } else {
                        format!(
                            r#"cd "$HOME" || exit 1; if test -L {repo}; then echo conflict; elif ! test -e {repo}; then echo missing; elif git -C {repo} rev-parse --resolve-git-dir . >/dev/null 2>&1 || git -C {repo} rev-parse --resolve-git-dir .git >/dev/null 2>&1; then echo ready; else echo conflict; fi"#
                        )
                    };
                    match ssh
                        .execute_command(&command)
                        .await
                        .as_deref()
                        .map(str::trim)
                    {
                        Ok("missing")
                            if normal(self.repo)
                                && self.repo.ends_with(".git")
                                && self.repo.len() <= 96 =>
                        {
                            return plan("create", owned);
                        }
                        Ok("missing") => return plan("missing", owned),
                        Ok("ready") => {}
                        _ => return plan("conflict", owned),
                    }
                }
            }
            _ => bail!("仅支持 SSH 上的 SFTP、FTP、Git"),
        }
        let state = if owned {
            "installed"
        } else if native {
            "ready"
        } else if image.is_some() {
            "deploy"
        } else {
            "unsupported"
        };
        plan(state, owned)
    }

    async fn connect(&self) -> Result<(SshClient, SshConfig)> {
        ensure!(
            self.profile.protocol == "SSH" && self.kind != "ssh",
            "请选择可登录的 SSH 连接和需要的组件"
        );
        let saved = connections::find(&self.profile.id)?;
        ensure!(
            self.profile.sanitized() == saved.sanitized(),
            "连接资料已更改，请刷新"
        );
        let config = connections::build_ssh_config(&saved, false)?;
        let mut ssh = SshClient::new();
        ssh.connect(&config).await?;
        Ok((ssh, config))
    }

    pub async fn check(&self, approval: Option<&str>) -> Result<Report> {
        self.perform(approval, false).await
    }
    pub async fn uninstall(&self, key: &str) -> Result<Report> {
        self.perform(Some(key), true).await
    }
    async fn perform(&self, approval: Option<&str>, remove: bool) -> Result<Report> {
        if let Some(key) = approval {
            ensure!(
                key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
                "请先检测并确认服务端版本"
            )
        }
        let (mut ssh, config) = self.connect().await?;
        let result = self.apply(&ssh, &config, approval, remove).await;
        let _ = ssh.disconnect().await;
        result
    }

    async fn apply(
        &self,
        ssh: &SshClient,
        config: &SshConfig,
        approval: Option<&str>,
        remove: bool,
    ) -> Result<Report> {
        let plan = self.inspect(ssh, config).await?;
        let Some(key) = approval else { return Ok(plan) };
        let expected = if remove {
            &plan.removal
        } else {
            &plan.approval
        };
        ensure!(
            expected.as_deref() == Some(key),
            "目标、版本或服务状态已变化，请重新检测"
        );
        if remove {
            let cmd = format!("{} --uninstall {}", launch(self.kind), plan.sha);
            let result = ssh
                .execute_command(&cmd)
                .await
                .context("卸载未完成，请关闭该组件的活动会话后重试")?;
            ensure!(
                result.trim() == format!("removed:{}", self.kind),
                "卸载未得到确认"
            );
            let mut after = self.inspect(ssh, config).await?;
            ensure!(
                after.removal.is_none()
                    && matches!(
                        after.state.as_str(),
                        "deploy" | "ready" | "root" | "create" | "missing"
                    ),
                "卸载后检查异常，请刷新"
            );
            after.detail = "已卸载所选内置程序，上传文件和 Git 仓库已保留。".into();
            return Ok(after);
        }
        match plan.state.as_str() {
            "deploy" | "ready" => {
                let arch = plan.arch;
                let img = bundle::image(self.kind, arch).context("没有适配程序")?;
                ssh.send_server(img.bytes, img.sha).await?;
            }
            "create" => {
                let repo = quote(self.repo);
                let cmd = if plan.removal.is_some() {
                    format!("{} init {repo}", launch("git"))
                } else {
                    format!(
                        r#"cd "$HOME" && umask 077 && mkdir -- {repo} && git init --bare -- {repo} && git -C {repo} symbolic-ref HEAD refs/heads/main"#
                    )
                };
                ssh.execute_command(&cmd)
                    .await
                    .context("裸仓库创建失败，未尝试覆盖")?;
            }
            _ => bail!("无可执行的部署操作"),
        }
        let after = self.inspect(ssh, config).await?;
        if matches!(plan.state.as_str(), "deploy" | "ready") {
            ensure!(after.removal.is_some(), "上传后服务端校验失败，请刷新");
        } else {
            ensure!(
                matches!(after.state.as_str(), "ready" | "installed"),
                "仓库自检失败"
            );
        }
        Ok(after)
    }
}
