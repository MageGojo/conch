//! Workspace groups are metadata. A group edit must never remove or reconnect hosts.
use crate::{connections::DEFAULT_FOLDER, model::PersistedWorkspace};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Change {
    Create {
        name: String,
    },
    Rename {
        from: String,
        name: String,
    },
    Delete {
        from: String,
        members: Vec<String>,
    },
    Move {
        id: String,
        from: String,
        to: String,
    },
}

pub fn names(w: &PersistedWorkspace) -> Vec<String> {
    let mut out = Vec::new();
    let mut found = std::collections::HashSet::new();
    for folder in w
        .named_groups
        .iter()
        .chain(w.connections.iter().map(|c| &c.folder))
    {
        if !folder.is_empty() && found.insert(folder.as_str()) {
            out.push(folder.clone());
        }
    }
    out
}

fn new_name(w: &PersistedWorkspace, value: &str, except: Option<&str>) -> Result<String> {
    let name = value.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control),
        "请输入 1–80 个有效字符"
    );
    ensure!(
        !name.eq_ignore_ascii_case(DEFAULT_FOLDER) && name != "未分组" && name != "全部连接",
        "不能使用内置分组名称"
    );
    ensure!(
        !w.named_groups
            .iter()
            .any(|x| Some(x.as_str()) != except && x.to_lowercase() == name.to_lowercase()),
        "分组已存在"
    );
    Ok(name.to_owned())
}

pub(crate) fn apply(w: &mut PersistedWorkspace, change: Change) -> Result<()> {
    w.named_groups = names(w);
    match change {
        Change::Create { name } => {
            let name = new_name(w, &name, None)?;
            w.named_groups.push(name);
        }
        Change::Rename { from, name } => {
            ensure!(from != DEFAULT_FOLDER, "不能重命名未分组");
            let name = new_name(w, &name, Some(&from))?;
            let current = w
                .named_groups
                .iter_mut()
                .find(|g| **g == from)
                .context("原分组已变更")?;
            *current = name.clone();
            for host in &mut w.connections {
                if host.folder == from {
                    host.folder = name.clone();
                }
            }
        }
        Change::Delete { from, mut members } => {
            ensure!(
                from != DEFAULT_FOLDER && w.named_groups.contains(&from),
                "该分组不存在或不能移除"
            );
            let mut ids: Vec<_> = w
                .connections
                .iter()
                .filter(|h| h.folder == from)
                .map(|h| h.id.clone())
                .collect();
            ids.sort();
            members.sort();
            ensure!(ids == members, "分组成员已变更，请重新确认");
            w.named_groups.retain(|x| *x != from);
            for host in &mut w.connections {
                if host.folder == from {
                    host.folder = DEFAULT_FOLDER.into();
                }
            }
        }
        Change::Move { id, from, to } => {
            ensure!(
                to == DEFAULT_FOLDER || w.named_groups.contains(&to),
                "目标分组已变更"
            );
            let host = w
                .connections
                .iter_mut()
                .find(|h| h.id == id)
                .context("连接已移除")?;
            ensure!(host.folder == from, "连接所在分组已变更");
            host.folder = to;
        }
    }
    Ok(())
}
