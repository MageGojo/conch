use super::*;
use crate::ssh::AuthMethod;
use serde_json::json;

fn saved() -> SavedConnection {
    serde_json::from_value(json!({"id":"profile-1","username":"demo","name":"fixture","host":"example.invalid","port":2228,"password":"not-in-command","private_key_path":"never-shown"})).unwrap()
}
fn config() -> SshConfig {
    SshConfig {
        host: "example.invalid".into(),
        port: 2228,
        username: "demo".into(),
        jump: None,
        insecure: false,
        usb: None,
        auth_method: AuthMethod::Agent,
    }
}
#[test]
fn preview_is_offline_and_never_exposes_the_credential() {
    let mut p = saved();
    for (kind, repo, token) in [
        ("ssh", "", "ssh -p 2228"),
        ("sftp", "", "sftp -P 2228"),
        ("git", "team/project.git", "ssh -p 2228"),
        ("ftp", "", "--start"),
    ] {
        let report = Service::new(&p, kind, repo).unwrap().commands();
        let text = serde_json::to_string(&report).unwrap();
        assert!(text.contains(token));
        assert!(!text.contains("not-in-command") && !text.contains("never-shown"));
        assert!(report.approval.is_none() && report.removal.is_none());
    }
    p.tags.push("jump:gateway".into());
    assert_eq!(
        Service::new(&p, "git", "/srv/demo.git")
            .unwrap()
            .commands()
            .commands
            .len(),
        1
    );
    p.protocol = "FTPS".into();
    assert!(
        Service::new(&p, "ftps", "").unwrap().commands().commands[1]
            .1
            .contains("--ssl-reqd")
    );
    assert!(Service::new(&p, "ssh", "").is_err());
}

#[test]
fn separate_tickets_bind_route_arch_service_action_and_repo() {
    let p = saved();
    let mut cfg = config();
    let a = bundle::image("git", "arm64");
    let b = bundle::image("git", "amd64");
    let git = Service::new(&p, "git", "one.git").unwrap();
    let deploy = git.plan("deploy", &cfg, a, false).unwrap();
    let create = git.plan("create", &cfg, a, true).unwrap();
    assert!(deploy.removal.is_none());
    let key = deploy.approval.unwrap();
    let remove = create.removal.unwrap();
    assert_ne!(key, remove);
    assert_ne!(create.approval.as_deref(), Some(&remove[..]));
    assert_ne!(key, git.ticket(&cfg, "deploy", b).unwrap());
    assert_ne!(
        key,
        Service::new(&p, "git", "two.git")
            .unwrap()
            .ticket(&cfg, "deploy", a)
            .unwrap()
    );
    assert_ne!(
        key,
        Service::new(&p, "sftp", "")
            .unwrap()
            .ticket(&cfg, "deploy", a)
            .unwrap()
    );
    cfg.jump = Some(Box::new(config()));
    assert_ne!(key, git.ticket(&cfg, "deploy", a).unwrap());
    cfg.port += 1;
    assert_ne!(remove, git.ticket(&cfg, "remove", a).unwrap());
    let native = git.plan("ready", &cfg, a, false).unwrap();
    assert!(native.approval.is_some() && native.removal.is_none());
    for state in ["unsupported", "conflict", "missing"] {
        let report = git.plan(state, &cfg, a, false).unwrap();
        assert!(report.removal.is_none() && report.approval.is_none());
    }
}

#[test]
fn creation_never_accepts_a_path_or_remote_shell_syntax() {
    let mut p = saved();
    for bad in [
        "-x.git",
        "../demo.git",
        "a.git;true",
        "/tmp/$var.git",
        "foo\n.git",
        "x/../a.git",
        "abc@remote:repo.git",
        "ssh://server/repo.git",
        ".git",
    ] {
        assert!(Service::new(&p, "git", bad).is_err(), "{bad}");
    }
    for existing in ["group/repo.git", "/srv/repo.git", "other"] {
        assert!(
            Service::new(&p, "git", existing)
                .unwrap()
                .plan("create", &config(), None, false)
                .is_err()
        );
    }
    assert!(Service::new(&p, "ftp", "foo.git").is_err());
    assert!(Service::new(&p, "other", "").is_err());
    p.host = "-oProxyCommand=bad".into();
    assert!(Service::new(&p, "ssh", "").is_err());
}

#[test]
fn builtin_servers_are_distinct_static_linux_elfs() {
    assert_eq!(bundle::architecture("Linux aarch64\n"), Some("arm64"));
    assert_eq!(bundle::architecture("Linux x86_64"), Some("amd64"));
    for name in ["Darwin arm64", "Linux armv7l", "Linux x86_64;foo", ""] {
        assert_eq!(bundle::architecture(name), None);
    }
    let mut seen = std::collections::HashSet::new();
    for kind in ["ftp", "sftp", "git"] {
        for (arch, machine) in [("amd64", 62), ("arm64", 183)] {
            let img = bundle::image(kind, arch).unwrap();
            assert!(seen.insert(img.sha));
            let data = img.bytes;
            assert!(data.starts_with(b"\x7fELF\x02\x01"));
            assert_eq!(data[18], machine);
            let offset = u64::from_le_bytes(data[32..40].try_into().unwrap()) as usize;
            let count = u16::from_le_bytes(data[56..58].try_into().unwrap()) as usize;
            let stride = u16::from_le_bytes(data[54..56].try_into().unwrap()) as usize;
            for i in 0..count {
                let start = offset + i * stride;
                let typ = u32::from_le_bytes(data[start..start + 4].try_into().unwrap());
                assert!(
                    !matches!(typ, 2 | 3),
                    "unexpected dynamic loader or dependencies"
                );
            }
            assert!(launch(kind).contains(img.sha));
        }
    }
    assert!(bundle::image("ssh", "arm64").is_none());
}
#[test]
fn bundled_commands_use_remote_binary_not_system_git() {
    let p = saved();
    for (kind, repo) in [("sftp", ""), ("git", "repo.git"), ("ftp", "")] {
        let report = Service::new(&p, kind, repo)
            .unwrap()
            .plan("installed", &config(), bundle::image(kind, "amd64"), true)
            .unwrap();
        assert!(report.uninstall.as_deref().unwrap().contains("--uninstall"));
        if kind != "ftp" {
            assert!(
                report
                    .commands
                    .iter()
                    .any(|(_, c)| c.contains(".conch-services-v2/"))
            );
        }
        assert!(report.install.is_none());
    }
}
