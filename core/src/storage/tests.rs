//! Isolated transaction and recovery regressions. No access to the real OS vault or HOME.
use super::*;
use std::{collections::HashMap, sync::Mutex};

#[derive(Default)]
struct Fake(Mutex<HashMap<String, Vec<u8>>>);
impl Vault for Fake {
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
        Ok(Zeroizing::new(
            self.0
                .lock()
                .unwrap()
                .get(id)
                .context("missing slot")?
                .clone(),
        ))
    }
    fn put(&self, id: &str, bytes: &[u8]) -> Result<()> {
        self.0.lock().unwrap().insert(id.into(), bytes.to_vec());
        Ok(())
    }
    fn erase(&self, id: &str) -> Result<()> {
        self.0.lock().unwrap().remove(id);
        Ok(())
    }
}
const LEGACY: &str = r#"{
 "connections":[
 {"id":"old","name":"fixture","host":"a.invalid","username":"tester","port":22,"authMethod":"publickey","privateKeyPath":"fixture","passphrase":"sentinel-phrase","password":"sentinel-pass","tags":["ios"],"folder":"Lab/Mobile"},
 {"id":"device","name":"fixture","host":"b.invalid","port":5555,"username":"shell","protocol":"ADB"}
 ],"tabs":[{"id":"tab","title":"Original","connection_id":"old"}],"active_connection_id":"device","active_tab_id":"tab","unknown":[42]
}"#;

#[test]
fn migration_and_keychain_round_trip_and_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let v = Fake::default();
    let store = Store {
        path: dir.path().join("workspace.json"),
        vault: &v,
    };
    fs::write(&store.path, LEGACY)?;
    assert!(store.edit::<()>(|_, _| bail!("abort")).is_err());
    assert_eq!(fs::read_to_string(&store.path)?, LEGACY);
    assert!(v.0.lock().unwrap().is_empty());
    store.edit(|w, _| {
        assert_eq!(w.connections.len(), 2);
        Ok(())
    })?;
    assert!(!store.path.exists());
    assert_eq!(recover(&store.open()?, &v)?.as_slice(), LEGACY.as_bytes());
    store.inspect(|w| {
        assert_eq!(w.tabs[0].id, "tab");
        assert_eq!(w.active_connection_id.as_deref(), Some("device"));
        assert_eq!(w.connections[1].protocol, "ADB");
        assert!(crate::connections::select(&w.connections, "fixture", true).is_err());
        let c = &mut w.connections[0];
        assert_eq!(c.id, "old");
        assert_eq!(c.folder, "Lab/Mobile");
        assert_eq!(c.private_key_path.as_deref(), Some("fixture"));
        assert!(c.password.is_none() && c.sanitized()["has_password"] == true);
        Staging::new(&v).hydrate(c)?;
        assert_eq!(c.password.as_deref(), Some("sentinel-pass"));
        assert_eq!(c.passphrase.as_deref(), Some("sentinel-phrase"));
        assert!(!workspace_to_json(w)?.contains("sentinel-"));
        Ok(())
    })?;
    assert!(
        !String::from_utf8_lossy(&fs::read(dir.path().join("workspace.sqlite3"))?)
            .contains("sentinel-")
    );
    store.edit(|w, v| {
        v.remove(&w.connections.remove(0));
        Ok(())
    })?;
    assert_eq!(v.0.lock().unwrap().len(), 1);
    Ok(())
}

#[test]
fn malformed_and_ambiguous_inputs_cannot_be_overwritten() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let v = Fake::default();
    let store = Store {
        path: dir.path().join("workspace.json"),
        vault: &v,
    };
    for bad in [
        "{".into(),
        "{}".into(),
        LEGACY.replace("\"device\"", "\"old\""),
    ] {
        fs::write(&store.path, &bad)?;
        assert!(store.edit(|_, _| Ok(())).is_err());
        assert_eq!(fs::read_to_string(&store.path)?, bad);
        assert!(v.0.lock().unwrap().is_empty());
    }
    Ok(())
}

#[test]
fn concurrent_writers_keep_every_unique_row() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let v = Fake::default();
    let store = Store {
        path: dir.path().join("workspace.json"),
        vault: &v,
    };
    std::thread::scope(|scope| {
        for n in 0..8 {
            let db = &store;
            scope.spawn(move || {
                db.edit(|w, _| {
                    let mut c = decode(LEGACY.as_bytes())?.connections.remove(1);
                    c.id = SavedConnection::new_id();
                    c.name = n.to_string();
                    w.connections.push(c);
                    Ok(())
                })
                .unwrap()
            });
        }
    });
    store.inspect(|w| {
        assert_eq!(w.connections.len(), 8);
        unique(w)
    })
}

#[test]
fn empty_groups_rename_move_and_delete_are_transactional() -> Result<()> {
    use crate::groups::{self, Change::*};
    let tmp = tempfile::tempdir()?;
    let vault = Fake::default();
    let db = Store {
        path: tmp.path().join("workspace.json"),
        vault: &vault,
    };
    fs::write(&db.path, LEGACY)?;
    let edit = |action| db.edit(|w, _| groups::apply(w, action));
    edit(Create {
        name: "Empty".into(),
    })?;
    db.inspect(|w| {
        assert!(groups::names(w).contains(&"Empty".into()));
        Ok(())
    })?;
    assert!(
        edit(Rename {
            from: "Lab/Mobile".into(),
            name: "Empty".into()
        })
        .is_err()
    );
    edit(Rename {
        from: "Lab/Mobile".into(),
        name: "Work".into(),
    })?;
    edit(Move {
        id: "old".into(),
        from: "Work".into(),
        to: "Empty".into(),
    })?;
    assert!(
        edit(Delete {
            from: "Empty".into(),
            members: vec![]
        })
        .is_err()
    );
    edit(Delete {
        from: "Empty".into(),
        members: vec!["old".into()],
    })?;
    db.inspect(|w| {
        assert!(w.named_groups.contains(&"Work".into()));
        assert!(!w.named_groups.contains(&"Empty".into()));
        assert_eq!(w.connections.len(), 2);
        assert_eq!(w.connections[0].id, "old");
        assert_eq!(w.connections[0].folder, crate::connections::DEFAULT_FOLDER);
        assert_eq!(w.tabs[0].connection_id, "old");
        let mut saved = w.connections[0].clone();
        Staging::new(&vault).hydrate(&mut saved)?;
        assert_eq!(saved.passphrase.as_deref(), Some("sentinel-phrase"));
        Ok(())
    })
}

#[test]
fn ios_password_survives_migration_and_an_edit_without_secret_fields() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let v = Fake::default();
    let store = Store {
        path: dir.path().join("workspace.json"),
        vault: &v,
    };
    let legacy = LEGACY.replace("publickey", "password");
    fs::write(&store.path, legacy)?;
    store.edit(|_, _| Ok(()))?;
    let before = store.inspect(|w| Ok(w.connections[0].vault_ref.clone()))?;
    store.edit(|w, _| {
        crate::connections::apply_patch(
            &mut w.connections[0],
            crate::connections::ConnectionPatch {
                name: Some("renamed".into()),
                ..Default::default()
            },
        )
    })?;
    let reopened = Store {
        path: store.path.clone(),
        vault: &v,
    };
    reopened.inspect(|w|{
        let c=&mut w.connections[0];
        assert_eq!(c.vault_ref,before);
        assert!(c.stored_password&&c.password.is_none());
        Staging::new(&v).hydrate(c)?;
        let cfg=crate::connections::build_ssh_config(c,false)?;
        assert!(matches!(cfg.auth_method,crate::ssh::AuthMethod::Password{password} if password=="sentinel-pass"));
        Ok(())
    })
}
