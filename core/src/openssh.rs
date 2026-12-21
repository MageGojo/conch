//! Import literal OpenSSH host profiles without invoking ssh, shell hooks or includes.
use crate::{
    connections::{NewConnection, build_connection},
    model::SavedConnection,
    storage,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Default)]
struct Block {
    hosts: Vec<String>,
    options: Vec<(String, String)>,
}

fn parse(text: &str, user: &str) -> Result<Vec<SavedConnection>> {
    let mut blocks = vec![Block {
        hosts: vec!["*".into()],
        ..Default::default()
    }];
    let mut aliases = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, rest) = line
            .split_once(|c: char| c.is_whitespace() || c == '=')
            .context("expected an SSH directive and value")?;
        let values = shlex::split(rest.trim_start().trim_start_matches('=').trim())
            .context("invalid SSH quoting")?;
        ensure!(!values.is_empty(), "missing value on line {}", n + 1);
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "host" => {
                for alias in &values {
                    ensure!(
                        !alias.contains(['!', '?']) && (alias == "*" || !alias.contains('*')),
                        "only literal Host aliases and global Host * are supported"
                    );
                    if alias != "*" && !aliases.contains(alias) {
                        aliases.push(alias.clone())
                    }
                }
                blocks.push(Block {
                    hosts: values,
                    ..Default::default()
                });
            }
            "match" | "include" | "proxycommand" | "localcommand" | "remotecommand"
            | "knownhostscommand" | "hostkeyalias" | "userknownhostsfile" | "certificatefile"
            | "identityagent" => bail!(
                "unsupported {key} on line {}; import a static profile instead",
                n + 1
            ),
            "hostname" | "port" | "user" | "identityfile" | "proxyjump" => {
                ensure!(
                    values.len() == 1 && !values[0].contains(['%', '$']),
                    "unsupported substitution on line {}",
                    n + 1
                );
                blocks
                    .last_mut()
                    .unwrap()
                    .options
                    .push((key, values[0].clone()));
            }
            _ => {}
        }
    }
    ensure!(
        !aliases.is_empty() && aliases.len() <= 2048,
        "no literal hosts or too many profiles"
    );
    let mut rows = Vec::new();
    let mut hops = HashMap::new();
    for name in aliases {
        let mut settings = HashMap::new();
        for block in &blocks {
            if block
                .hosts
                .iter()
                .any(|a| a == "*" || a.eq_ignore_ascii_case(&name))
            {
                for (key, val) in &block.options {
                    settings.entry(key.as_str()).or_insert(val.as_str());
                }
            }
        }
        let get = |k: &str| settings.get(k).copied();
        let key = get("identityfile").filter(|v| *v != "none");
        let c = build_connection(NewConnection {
            name: name.clone(),
            host: get("hostname").unwrap_or(&name).to_owned(),
            username: get("user").unwrap_or(user).to_owned(),
            port: get("port").unwrap_or("22").parse()?,
            protocol: "SSH".into(),
            folder: "OpenSSH".into(),
            auth_method: if key.is_some() { "publickey" } else { "agent" }.into(),
            private_key_path: key.map(str::to_owned),
            ..Default::default()
        })?;
        if let Some(jump) = get("proxyjump").filter(|s| *s != "none") {
            hops.insert(c.name.clone(), jump.to_owned());
        }
        rows.push(c);
    }
    let ids: HashMap<_, _> = rows
        .iter()
        .map(|c| (c.name.clone(), c.id.clone()))
        .collect();
    ensure!(ids.len() == rows.len(), "duplicate host names");
    for c in &mut rows {
        let mut seen = HashSet::new();
        let mut point = &c.name;
        while let Some(next) = hops.get(point) {
            ensure!(
                seen.insert(next) && seen.len() <= 4,
                "jump cycle or more than four gateways"
            );
            let id = ids
                .get(next)
                .context("ProxyJump must name another literal imported Host")?;
            if seen.len() == 1 {
                c.tags.push(format!("jump:{id}"));
            }
            point = next;
        }
    }
    Ok(rows)
}

/// An application must present the exact preview digest before applying it.
pub fn import(path: &Path, user: &str, approved: Option<&str>) -> Result<Value> {
    let meta = path.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 2 * 1024 * 1024,
        "choose a static config file under 2 MiB"
    );
    let text = std::fs::read_to_string(path)?;
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&(user, &text))?));
    let rows = parse(&text, user)?;
    let names: Vec<_> = rows.iter().map(|c| c.name.clone()).collect();
    if let Some(expected) = approved {
        ensure!(
            expected == digest,
            "SSH configuration changed since preview"
        );
        storage::import_connections(rows)?;
    }
    Ok(json!({"count":names.len(),"names":names,"digest":digest,"applied":approved.is_some()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_static_profiles_with_ordered_defaults() -> Result<()> {
        let rows = parse(
            "Host jump\n User operator\nHost api\n HostName example.invalid\n ProxyJump jump\n IdentityFile \"~/lab key\"\nHost *\n Port=2200",
            "local",
        )?;
        assert_eq!(rows[0].auth_method, "agent");
        assert_eq!(rows[1].port, 2200);
        assert_eq!(rows[1].private_key_path.as_deref(), Some("~/lab key"));
        assert_eq!(rows[1].tags, vec![format!("jump:{}", rows[0].id)]);
        assert!(parse("Host x\nProxyCommand ignored", "test").is_err());
        assert!(parse("Host x\nProxyJump x", "test").is_err());
        Ok(())
    }
}
