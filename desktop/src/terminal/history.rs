//! Only successful, low-risk command lines. No output, environment, cwd or credentials.
use super::confirm::destructive;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path};
use tempfile::NamedTempFile;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub command: String,
    pub uses: u32,
}

type History = BTreeMap<String, Vec<Entry>>;
pub enum Edit<'a> {
    Read,
    Clear,
    Remember(&'a str),
}

pub(super) fn safe(line: &str) -> bool {
    if line.len() > 220
        || line.starts_with(char::is_whitespace)
        || line
            .chars()
            .any(|c| c.is_control() || "|&;<>=$#(){}@\x60".contains(c))
        || destructive(line)
    {
        return false;
    }
    let lo = line.to_lowercase();
    if [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "credential",
        "authorization",
        "cookie",
        "private",
        "api_key",
        "api-key",
        "apikey",
        ".env",
        "id_rsa",
        "id_ed25519",
        ".pem",
        ".key",
        ".ssh",
        "bearer",
    ]
    .iter()
    .any(|s| lo.contains(s))
    {
        return false;
    }
    let Some(parts) = shlex::split(line) else {
        return false;
    };
    let Some((first, args)) = parts.split_first() else {
        return false;
    };
    if args
        .iter()
        .any(|s| s.split(['/', '\\']).any(|part| part.len() > 42))
    {
        return false;
    }
    match first.to_ascii_lowercase().as_str() {
        "ls" | "ll" | "pwd" | "cd" | "dir" | "get-location" | "get-childitem" | "set-location"
        | "whoami" | "uname" | "df" | "du" | "free" | "uptime" | "date" | "id" | "ps" | "top"
        | "which" | "stat" | "file" | "head" | "tail" | "cat" | "wc" | "lsblk" | "ipconfig"
        | "ifconfig" | "sw_vers" | "get-process" | "get-date" | "get-content" | "get-psdrive"
        | "tasklist" | "systeminfo" | "getprop" | "lsusb" => true,
        "git" => matches!(
            args.first().map(String::as_str),
            Some("status" | "branch" | "log" | "diff" | "show")
        ),
        "docker" => matches!(
            args.first().map(String::as_str),
            Some("ps" | "images" | "stats")
        ),
        "cargo" => matches!(
            args.first().map(String::as_str),
            Some("test" | "build" | "check" | "fmt")
        ),
        "npm" | "pnpm" | "yarn" => matches!(
            args.first().map(String::as_str),
            Some("run" | "dev" | "test" | "build")
        ),
        "systemctl" => matches!(
            args.first().map(String::as_str),
            Some("status" | "list-units")
        ),
        _ => false,
    }
}

pub fn access(path: &Path, id: &str, edit: Edit<'_>) -> Result<Vec<Entry>> {
    let scope = if id.is_empty() {
        "local".to_owned()
    } else {
        format!("remote:{id}")
    };
    let mut history: History = match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                m.is_file() && m.len() <= 8 * 1024 * 1024,
                "无效的常用命令文件"
            );
            serde_json::from_slice(&fs::read(path)?)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => History::new(),
        Err(e) => return Err(e.into()),
    };
    let mut records = history.remove(&scope).unwrap_or_default();
    records.retain(|e| safe(&e.command));
    match edit {
        Edit::Read => return Ok(records),
        Edit::Clear => records.clear(),
        Edit::Remember(input) => {
            if !safe(input) {
                return Ok(records);
            }
            let uses = records
                .iter()
                .find(|e| e.command == input)
                .map_or(1, |e| e.uses.saturating_add(1));
            records.retain(|e| e.command != input);
            records.insert(
                0,
                Entry {
                    command: input.to_owned(),
                    uses,
                },
            );
            records.truncate(60);
            history.insert(scope, records.clone());
        }
    }
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    serde_json::to_writer(&mut tmp, &history)?;
    tmp.flush()?;
    tmp.persist(path)?;
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_history_is_deduplicated_bounded_and_clearable() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("history.json");
        for _ in 0..2 {
            access(&p, "phone", Edit::Remember("ls -la")).unwrap();
        }
        assert_eq!(access(&p, "phone", Edit::Read).unwrap()[0].uses, 2);
        assert!(access(&p, "", Edit::Read).unwrap().is_empty());
        for i in 0..75 {
            access(&p, "", Edit::Remember(&format!("cd 'test {i}'"))).unwrap();
        }
        let recent = access(&p, "", Edit::Read).unwrap();
        assert_eq!(recent.len(), 60);
        assert_eq!(recent[0].command, "cd 'test 74'");
        access(&p, "phone", Edit::Clear).unwrap();
        assert!(access(&p, "phone", Edit::Read).unwrap().is_empty());
        assert_eq!(access(&p, "", Edit::Read).unwrap().len(), 60);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(p).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    #[test]
    fn risky_or_secret_lines_are_not_persisted() {
        for cmd in [
            "rm -r demo",
            " ls",
            "ls;echo hidden",
            "echo hidden",
            "cat .env",
            "cat ~/.ssh/config",
            "ls -l | cat",
            "export TEST=hidden",
            "pwd && rm a",
            "curl -u a:b",
            "ls $(pwd)",
            "git status --token hidden",
            "ls '\n'",
            "ls --password=hidden",
            "ssh user@host",
        ] {
            assert!(!safe(cmd), "{cmd}")
        }
        for cmd in [
            "ls",
            "ll",
            "pwd",
            "cd ..",
            "cd 'folder name'",
            "git status",
            "df -h",
        ] {
            assert!(safe(cmd), "{cmd}")
        }
    }
}
