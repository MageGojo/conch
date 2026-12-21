//! Read-only desktop helpers for the local directory and resource strip.
use anyhow::{Result, ensure};
use r_shell_core::native_backend::session::Sessions;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

pub fn local_list(requested: &str) -> Result<Value> {
    let path = match requested {
        "." | "" => std::env::home_dir().ok_or_else(|| anyhow::anyhow!("本机主目录不可用"))?,
        _ => {
            ensure!(Path::new(requested).is_absolute(), "请输入绝对路径");
            Path::new(requested).to_owned()
        }
    }
    .canonicalize()?;
    let mut rows = Vec::new();
    for item in fs::read_dir(&path)? {
        let entry = item?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_secs());
        #[cfg(unix)]
        let (mode, owner) = {
            use std::os::unix::fs::MetadataExt;
            (
                format!("{:04o}", meta.mode() & 0o7777),
                format!("{}/{}", meta.uid(), meta.gid()),
            )
        };
        #[cfg(not(unix))]
        let (mode, owner) = (String::new(), String::new());
        rows.push(json!({"name":name,"dir":meta.is_dir(),"link":meta.is_symlink(),"size":meta.len(),"mode":mode,"owner":owner,"modified":modified}));
    }
    rows.sort_by_cached_key(|r| {
        (
            r["dir"] != true,
            r["name"].as_str().unwrap_or_default().to_lowercase(),
        )
    });
    let root = path.to_string_lossy();
    #[cfg(windows)]
    let root = root.trim_start_matches(r"\\?\").replace('\\', "/");
    Ok(json!({"root":root,"files":rows}))
}

// Only executable names, never arguments or environment. Missing ps on
// appliance targets should leave this one table empty, not stop monitoring.
fn parse_processes(raw: &str) -> Value {
    let mut rows = Vec::new();
    for line in raw.lines() {
        let mut fields = line.split_whitespace();
        let (Some(cpu), Some(memory), Some(first)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(cpu), Ok(memory)) = (cpu.parse::<f32>(), memory.parse::<f32>()) else {
            continue;
        };
        if !cpu.is_finite() || !memory.is_finite() || cpu < 0. || memory < 0. {
            continue;
        }
        let mut name = first.to_owned();
        for part in fields {
            name.push(' ');
            name.push_str(part);
        }
        let short = name
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect::<String>();
        if !short.is_empty() {
            rows.push((cpu, memory, short))
        }
    }
    rows.sort_by(|a, b| b.0.max(b.1).total_cmp(&a.0.max(a.1)));
    Value::Array(
        rows.into_iter()
            .take(64)
            .map(|(cpu, memory, name)| json!({"cpu":cpu,"memory":memory,"name":name}))
            .collect(),
    )
}

pub async fn processes(pool: &Sessions, id: &str) -> Value {
    let read = async {
        let output = if id.is_empty() {
            #[cfg(unix)]
            {
                let result = tokio::process::Command::new("/bin/ps")
                    .env("LC_ALL", "C")
                    .args(["-A", "-o", "pcpu=", "-o", "pmem=", "-o", "comm="])
                    .kill_on_drop(true)
                    .output()
                    .await
                    .ok()?;
                String::from_utf8_lossy(&result.stdout).into_owned()
            }
            #[cfg(not(unix))]
            {
                String::new()
            }
        } else {
            pool.run(id, true, |m| async move {
                m.execute_command_raw(id, "LC_ALL=C ps -A -o pcpu= -o pmem= -o comm= 2>/dev/null")
                    .await
            })
            .await
            .ok()?
        };
        Some(parse_processes(&output))
    };
    tokio::time::timeout(Duration::from_secs(4), read)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!([]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn process_columns_and_file_metadata_are_real() {
        let rows = parse_processes(" 0.1 2.0 /bin/worker\n 58.2 0.7 /opt/Test App\nunsupported");
        assert_eq!(rows[0]["name"], "Test App");
        assert_eq!(rows[1]["memory"], 2.);
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("示例.txt"), b"abc").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let listing = local_list(dir.path().to_str().unwrap()).unwrap();
        assert_eq!(listing["files"][0]["dir"], true);
        assert_eq!(listing["files"][1]["size"], 3);
        assert!(listing["files"][1]["modified"].as_u64().is_some());
        assert!(local_list("relative").is_err());
    }
}
