//! Cross-platform login auto-start registration for Conch Desktop.
//! Keeps the desktop app (and its persistent MCP/ACP token listeners) running automatically on boot/login.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const MACOS_LABEL: &str = "cn.conch.app";

#[cfg(test)]
static MOCK_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Resolve the `.app` bundle or executable path to launch at login.
pub fn resolve_launch_target(exe: &Path, default_app: &Path) -> LaunchTarget {
    // `<Bundle>.app/Contents/MacOS/<Bin>` -> `<Bundle>.app`
    if let Some(macos_dir) = exe.parent()
        && macos_dir.file_name().and_then(|s| s.to_str()) == Some("MacOS")
        && let Some(contents_dir) = macos_dir.parent()
        && contents_dir.file_name().and_then(|s| s.to_str()) == Some("Contents")
        && let Some(bundle_dir) = contents_dir.parent()
        && bundle_dir.extension().and_then(|s| s.to_str()) == Some("app")
    {
        return LaunchTarget::AppBundle(bundle_dir.to_path_buf());
    }
    if default_app.exists() {
        return LaunchTarget::AppBundle(default_app.to_path_buf());
    }
    LaunchTarget::Executable(exe.to_path_buf())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    AppBundle(PathBuf),
    Executable(PathBuf),
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn render_macos_plist(target: &LaunchTarget) -> String {
    let args = match target {
        LaunchTarget::AppBundle(app) => vec![
            "/usr/bin/open".to_string(),
            "-a".to_string(),
            app.to_string_lossy().into_owned(),
        ],
        LaunchTarget::Executable(bin) => vec![bin.to_string_lossy().into_owned()],
    };
    let mut items = String::new();
    for arg in args {
        items.push_str(&format!("    <string>{}</string>\n", xml_escape(&arg)));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{MACOS_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{items}  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    )
}

pub fn write_plist_atomic(plist_path: &Path, content: &str) -> Result<()> {
    use std::io::Write;
    let dir = plist_path
        .parent()
        .context("missing LaunchAgents parent directory")?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(content.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(plist_path)?;
    Ok(())
}

#[cfg(all(not(test), target_os = "macos"))]
fn macos_plist_path() -> Result<PathBuf> {
    let home = std::env::home_dir().context("无法确定用户主目录")?;
    Ok(home
        .join("Library/LaunchAgents")
        .join(format!("{MACOS_LABEL}.plist")))
}

#[cfg(all(not(test), target_os = "linux"))]
fn linux_autostart_path() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
        .context("无法确定配置目录")?;
    Ok(base.join("autostart/conch.desktop"))
}

pub fn is_enabled() -> bool {
    #[cfg(test)]
    {
        return MOCK_ENABLED.load(std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(not(test))]
    {
        platform_is_enabled().unwrap_or(false)
    }
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    #[cfg(test)]
    {
        MOCK_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
        return Ok(());
    }
    #[cfg(not(test))]
    {
        platform_set_enabled(enabled)
    }
}

/// Ensure system login auto-start is aligned when a persistent grant is active.
pub fn ensure_enabled() {
    let _ = set_enabled(true);
}

#[cfg(all(not(test), target_os = "macos"))]
fn current_uid() -> Option<String> {
    let out = std::process::Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[cfg(all(not(test), target_os = "macos"))]
fn platform_is_enabled() -> Result<bool> {
    let path = macos_plist_path()?;
    if !path.is_file() {
        return Ok(false);
    }
    let body = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(body.contains("<key>RunAtLoad</key>") && body.contains("<true/>"))
}

#[cfg(all(not(test), target_os = "macos"))]
fn platform_set_enabled(enabled: bool) -> Result<()> {
    let plist = macos_plist_path()?;
    if enabled {
        let exe = std::env::current_exe().context("无法读取当前程序路径")?;
        let target = resolve_launch_target(&exe, Path::new("/Applications/Conch.app"));
        let content = render_macos_plist(&target);
        let unchanged = std::fs::read_to_string(&plist)
            .ok()
            .is_some_and(|old| old == content);
        if !unchanged {
            write_plist_atomic(&plist, &content)?;
        }
        if let Some(uid) = current_uid() {
            let domain = format!("gui/{uid}");
            let service = format!("{domain}/{MACOS_LABEL}");
            let loaded = std::process::Command::new("/bin/launchctl")
                .args(["print", &service])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !loaded {
                let _ = std::process::Command::new("/bin/launchctl")
                    .args(["bootstrap", &domain])
                    .arg(&plist)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        }
    } else {
        if let Some(uid) = current_uid() {
            let domain = format!("gui/{uid}");
            let _ = std::process::Command::new("/bin/launchctl")
                .args(["bootout", &domain])
                .arg(&plist)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        match std::fs::remove_file(&plist) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("无法移除开机自启动配置"),
        }
    }
    Ok(())
}

#[cfg(all(not(test), target_os = "windows"))]
fn platform_is_enabled() -> Result<bool> {
    let status = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Conch",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    Ok(status.success())
}

#[cfg(all(not(test), target_os = "windows"))]
fn platform_set_enabled(enabled: bool) -> Result<()> {
    if enabled {
        let exe = std::env::current_exe().context("无法读取当前程序路径")?;
        let quoted = format!("\"{}\"", exe.to_string_lossy());
        let status = std::process::Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Conch",
                "/t",
                "REG_SZ",
                "/d",
                &quoted,
                "/f",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        anyhow::ensure!(status.success(), "写入 Windows 开机自启注册表失败");
    } else {
        let _ = std::process::Command::new("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Conch",
                "/f",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    Ok(())
}

#[cfg(all(not(test), target_os = "linux"))]
fn platform_is_enabled() -> Result<bool> {
    Ok(linux_autostart_path()?.is_file())
}

#[cfg(all(not(test), target_os = "linux"))]
fn platform_set_enabled(enabled: bool) -> Result<()> {
    let path = linux_autostart_path()?;
    if enabled {
        let exe = std::env::current_exe().context("无法读取当前程序路径")?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Conch\nExec=\"{}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.to_string_lossy()
        );
        write_plist_atomic(&path, &entry)?;
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("无法移除开机自启动配置"),
        }
    }
    Ok(())
}

#[cfg(all(
    not(test),
    not(any(target_os = "macos", target_os = "windows", target_os = "linux"))
))]
fn platform_is_enabled() -> Result<bool> {
    Ok(false)
}

#[cfg(all(
    not(test),
    not(any(target_os = "macos", target_os = "windows", target_os = "linux"))
))]
fn platform_set_enabled(_enabled: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_bundle_and_writes_valid_launch_agent_plist() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bundle_exe = dir.path().join("Conch.app/Contents/MacOS/Conch");
        let target = resolve_launch_target(&bundle_exe, Path::new("/nonexistent/Conch.app"));
        assert_eq!(
            target,
            LaunchTarget::AppBundle(dir.path().join("Conch.app"))
        );
        let plist = render_macos_plist(&target);
        assert!(plist.contains("<string>cn.conch.app</string>"));
        assert!(plist.contains("<string>/usr/bin/open</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<true/>"));

        let plist_path = dir.path().join("LaunchAgents/cn.conch.app.plist");
        write_plist_atomic(&plist_path, &plist)?;
        assert_eq!(std::fs::read_to_string(&plist_path)?, plist);
        Ok(())
    }
}
