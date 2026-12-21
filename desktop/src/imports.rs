//! A drop is only a preview until a single-use, destination-bound confirmation.
use anyhow::{Context, Result, ensure};
use r_shell_core::model::SavedConnection;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

const LIMIT: usize = 10000;
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub relative: String,
    pub folder: bool,
    pub size: u64,
    modified: SystemTime,
}
impl Item {
    pub fn unchanged(&self) -> Result<()> {
        let meta = fs::symlink_metadata(&self.path)?;
        ensure!(
            !meta.is_symlink()
                && self.path.canonicalize()? == self.path
                && self.folder == meta.is_dir()
                && (self.folder || (meta.is_file() && meta.len() == self.size))
                && self.modified == meta.modified()?,
            "本机项目已变化，请重新选择：{}",
            self.relative
        );
        Ok(())
    }
}
pub struct Plan {
    ticket: u64,
    created: Instant,
    endpoint: Value,
    pub base: String,
    pub entries: Vec<Item>,
    pub bytes: u64,
    pub files: usize,
}
fn identity(p: &SavedConnection) -> Value {
    json!([p.id, p.protocol, p.host, p.port, p.username, p.tags])
}
fn path_of(value: &str) -> Result<PathBuf> {
    ensure!(
        !value.is_empty() && !value.contains(['\r', '\n', '\0']),
        "无效文件路径"
    );
    let path = if value.starts_with("file:") {
        let u = url::Url::parse(value)?;
        ensure!(
            u.host_str().is_none() && u.query().is_none() && u.fragment().is_none(),
            "只支持本机项目"
        );
        u.to_file_path()
            .map_err(|_| anyhow::anyhow!("无效文件地址"))?
    } else {
        PathBuf::from(value)
    };
    ensure!(
        path.is_absolute()
            && path.file_name().is_some()
            && !path.to_string_lossy().starts_with("\\\\"),
        "仅能导入本机文件或文件夹，不能导入链接或磁盘根目录"
    );
    ensure!(
        !fs::symlink_metadata(&path)?.is_symlink(),
        "请直接选择文件，不能导入符号链接"
    );
    path.canonicalize().map_err(Into::into)
}
fn scan(path: &Path, parent: &str, depth: usize, items: &mut Vec<Item>) -> Result<()> {
    ensure!(
        depth <= 64 && items.len() < LIMIT,
        "目录层数超过 64 或项目超过 10000"
    );
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("文件名不是有效的 UTF-8")?;
    ensure!(
        !name.contains(['\\', '/', ':'])
            && !name.chars().any(char::is_control)
            && name != "."
            && name != "..",
        "不能导入特殊路径"
    );
    let relative = if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    };
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.is_dir() || m.is_file(),
        "不能导入符号链接或特殊文件：{relative}"
    );
    items.push(Item {
        path: path.to_owned(),
        relative: relative.clone(),
        folder: m.is_dir(),
        size: if m.is_dir() { 0 } else { m.len() },
        modified: m.modified()?,
    });
    if m.is_dir() {
        for child in fs::read_dir(path)? {
            scan(&child?.path(), &relative, depth + 1, items)?;
        }
    }
    Ok(())
}
impl Plan {
    fn build(endpoint: Value, base: String, sources: Vec<String>) -> Result<Self> {
        ensure!(
            base.starts_with('/')
                && !base.contains(['\0', '\r', '\n'])
                && !base.split('/').any(|p| matches!(p, "." | "..")),
            "请先打开远端目标目录"
        );
        ensure!(
            !sources.is_empty() && sources.len() <= LIMIT,
            "请选择文件或文件夹"
        );
        let mut entries = Vec::new();
        for source in sources {
            scan(&path_of(&source)?, "", 0, &mut entries)?;
        }
        let mut names = HashSet::new();
        let mut bytes = 0u64;
        let mut files = 0;
        for it in &entries {
            ensure!(
                names.insert(it.relative.to_lowercase()),
                "存在重复目标名：{}",
                it.relative
            );
            bytes = bytes.checked_add(it.size).context("总大小超出限制")?;
            if !it.folder {
                files += 1;
            }
        }
        Ok(Self {
            ticket: NEXT.fetch_add(1, Ordering::Relaxed),
            created: Instant::now(),
            endpoint,
            base,
            entries,
            files,
            bytes,
        })
    }
    pub fn check_destination(
        &self,
        root: &str,
        existing: &[r_shell_core::ssh::SftpEntry],
    ) -> Result<()> {
        ensure!(root == self.base, "远端路径已变化，未上传");
        let names: HashSet<_> = existing.iter().map(|e| e.name.to_lowercase()).collect();
        for item in &self.entries {
            if !item.relative.contains('/') {
                ensure!(
                    !names.contains(&item.relative.to_lowercase()),
                    "远端已有「{}」，请先改名或选择其他目录",
                    item.relative
                );
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Imports(Mutex<Option<Plan>>);
impl Imports {
    pub async fn prepare(&self, p: &SavedConnection, base: &str, data: &Value) -> Result<Value> {
        let endpoint = identity(p);
        let sources = serde_json::from_value(data["sources"].clone())?;
        let base = base.to_owned();
        let plan =
            tokio::task::spawn_blocking(move || Plan::build(endpoint, base, sources)).await??;
        let response = json!({"ticket":plan.ticket,"files":plan.files,"folders":plan.entries.len()-plan.files,
            "bytes":plan.bytes,"names":plan.entries.iter().filter(|i|!i.relative.contains('/')).take(6).map(|i|&i.relative).collect::<Vec<_>>()});
        *self.0.lock().unwrap() = Some(plan);
        Ok(response)
    }
    pub fn take(&self, p: &SavedConnection, data: &Value) -> Result<Plan> {
        let mut lock = self.0.lock().unwrap();
        let plan = lock.as_ref().context("请重新拖入并确认")?;
        ensure!(
            Some(plan.ticket) == data["ticket"].as_u64()
                && data["confirmed"] == true
                && plan.endpoint == identity(p)
                && data["path"] == plan.base
                && plan.created.elapsed() < Duration::from_secs(180),
            "导入目标已变化或超时，未上传"
        );
        Ok(lock.take().unwrap())
    }
    pub fn cancel(&self, ticket: Option<u64>) {
        let mut lock = self.0.lock().unwrap();
        if lock.as_ref().is_some_and(|p| Some(p.ticket) == ticket) {
            lock.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn profile() -> SavedConnection {
        serde_json::from_value(
            json!({"id":"qa","name":"A","host":"example.invalid","username":"demo","port":22}),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_mixed_drop_is_single_use_and_pinned_to_target_and_directory() {
        let root = tempdir().unwrap();
        let batch = root.path().join("文件夹 #1");
        fs::create_dir_all(batch.join("sub/empty")).unwrap();
        fs::write(batch.join("sub/测试.txt"), b"nested").unwrap();
        let extra = root.path().join("more.bin");
        fs::write(&extra, b"1234").unwrap();
        let sources = [
            url::Url::from_file_path(batch).unwrap().to_string(),
            url::Url::from_file_path(&extra).unwrap().to_string(),
        ];
        let requests = Imports::default();
        let mut saved = profile();
        let preview = requests
            .prepare(&saved, "/dest", &json!({"sources":sources}))
            .await
            .unwrap();
        assert_eq!(preview["bytes"], 10);
        assert_eq!(preview["files"], 2);
        assert_eq!(preview["folders"], 3);
        let mut confirm = json!({"ticket":preview["ticket"],"path":"/other","confirmed":true});
        assert!(requests.take(&saved, &confirm).is_err());
        confirm["path"] = json!("/dest");
        saved.port = 33;
        assert!(requests.take(&saved, &confirm).is_err());
        let plan = requests.take(&profile(), &confirm).unwrap();
        assert!(requests.take(&profile(), &confirm).is_err());
        assert!(
            plan.entries
                .iter()
                .any(|item| item.relative == "文件夹 #1/sub/empty" && item.folder)
        );
        let item = plan
            .entries
            .iter()
            .find(|it| it.relative == "more.bin")
            .unwrap();
        item.unchanged().unwrap();
        fs::write(&extra, b"changed").unwrap();
        assert!(item.unchanged().is_err());
        assert!(plan.check_destination("/other", &[]).is_err());
    }

    #[test]
    fn no_links_duplicates_or_web_addresses() {
        let root = tempdir().unwrap();
        let a = root.path().join("source");
        fs::write(&a, b"demo").unwrap();
        let name = a.to_str().unwrap().to_owned();
        for paths in [
            vec!["https://example.invalid/demo".to_string()],
            vec!["file://untrusted/tmp/value".into()],
            vec![name.clone(), name],
        ] {
            assert!(Plan::build(json!(null), "/dest".into(), paths).is_err());
        }
        #[cfg(unix)]
        {
            let symlink = root.path().join("sym");
            std::os::unix::fs::symlink(&a, &symlink).unwrap();
            assert!(
                Plan::build(
                    json!(null),
                    "/dest".into(),
                    vec![root.path().display().to_string()]
                )
                .is_err()
            );
        }
    }
}
