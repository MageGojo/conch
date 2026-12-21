use anyhow::{Result, bail};
use clap::Args;
use r_shell_core::{connections, services::Service, storage};
use std::time::Duration;

#[derive(Debug, Args)]
pub struct Options {
    /// Saved SSH profile ID/name; FTP(S) profiles support offline commands only.
    #[arg(short = 'c', long)]
    connection: String,
    #[arg(value_parser=["ssh","git","sftp","ftp","ftps"])]
    kind: String,
    /// Optional bare repository in the user's home (e.g. project.git).
    #[arg(long, default_value = "")]
    repo: String,
    /// Check the selected component without installing anything.
    #[arg(long,conflicts_with_all=["install","start"])]
    check: bool,
    /// Recheck and apply the exact plan returned by --check.
    #[arg(long, value_name = "PLAN_SHA256", conflicts_with = "start")]
    install: Option<String>,
    /// Remove only the identified bundled service, preserving repositories and files.
    #[arg(long,value_name="PLAN_SHA256",conflicts_with_all=["check","start","install"])]
    uninstall: Option<String>,
    /// Run the installed FTP bridge in the foreground until Ctrl+C.
    #[arg(long, conflicts_with = "json")]
    start: bool,
    #[arg(long)]
    json: bool,
}

pub async fn run(opts: Options) -> Result<()> {
    let catalog = storage::load_workspace()?;
    let profile = connections::select(&catalog.connections, &opts.connection, true)?;
    let service = Service::new(profile, &opts.kind, &opts.repo)?;
    if opts.start {
        if opts.kind != "ftp" || profile.protocol != "SSH" {
            bail!("--start requires ftp and a saved SSH profile");
        }
        let password = super::prompt_password(
            "New session-only FTP password (12+ characters; do not reuse SSH password): ",
        )?;
        let session = service.start(&password).await?;
        drop(password);
        println!("FTP via SSH: 127.0.0.1:2121, user conch. Ctrl+C stops the server and forwards.");
        let mut poll = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                result=tokio::signal::ctrl_c()=>{result?;break;},
                _=poll.tick()=>if !session.running(){if session.was_removed(){println!("FTP service removed");break;}bail!("FTP session ended")}
            }
        }
        session.stop().await;
        return Ok(());
    }
    let report = if let Some(key) = opts.uninstall.as_deref() {
        service.uninstall(key).await?
    } else if opts.check || opts.install.is_some() {
        service.check(opts.install.as_deref()).await?
    } else {
        service.commands()
    };
    if opts.json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        println!(
            "{} · {} · {}\n{}",
            report.endpoint, opts.kind, report.state, report.detail
        );
        if !report.platform.is_empty() {
            println!(
                "{} · {} bytes · SHA256 {}",
                report.platform, report.bytes, report.sha
            );
        }
        if let Some(cmd) = report.uninstall {
            println!("卸载内置服务端（保留数据）:\n  {cmd}");
        }
        for (label, cmd) in report.commands {
            println!("{label}:\n  {cmd}");
        }
        for step in report.steps {
            println!("计划: {step}");
        }
        if let Some(cmd) = report.install {
            println!("核对以上计划后执行:\n  {cmd}");
        }
    }
    Ok(())
}
