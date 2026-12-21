//! Geometry is independent of credentials and transport lifetime. Persist on drop, not on every frame.
use anyhow::{Context, Result, bail, ensure};
use r_shell_core::storage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Mutex};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}
type Positions = BTreeMap<String, Point>;
#[derive(Default)]
pub struct Layout(Mutex<()>);
impl Layout {
    pub fn update(&self, request: &Value) -> Result<Value> {
        let path = storage::workspace_path()?.with_file_name("topology-v1.json");
        self.apply(&path, request)
    }
    fn apply(&self, path: &Path, req: &Value) -> Result<Value> {
        let _guard = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("layout lock unavailable"))?;
        let action = req["action"].as_str().unwrap_or("load");
        let mut points: Positions = if action == "reset" {
            Positions::new()
        } else {
            match fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes).context("布局无法读取，请重置布局")?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Positions::new(),
                Err(e) => return Err(e.into()),
            }
        };
        match action {
            "load" => return Ok(serde_json::to_value(points)?),
            "save" => {
                let patch: Positions = serde_json::from_value(req["points"].clone())?;
                for (id, p) in patch {
                    ensure!(
                        (id == "local" || id.starts_with("host:"))
                            && id.len() <= 512
                            && !id.chars().any(char::is_control),
                        "invalid node ID"
                    );
                    ensure!(
                        p.x.abs() <= 1_000_000. && p.y.abs() <= 1_000_000.,
                        "invalid node position"
                    );
                    points.insert(id, p);
                }
            }
            "reset" => {}
            _ => bail!("unknown layout action"),
        }
        let parent = path.parent().context("missing settings folder")?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(&serde_json::to_vec(&points)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(serde_json::to_value(points)?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn preserves_other_positions_on_disk_and_validates_drops() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("graph.json");
        for id in ["local", "host:alpha", "host:beta"] {
            Layout::default().apply(
                &file,
                &json!({"action":"save","points":{(id):{"x":23.0,"y":-14.0}}}),
            )?;
        }
        let layout = Layout::default();
        layout.apply(
            &file,
            &json!({"action":"save","points":{"host:beta":{"x":12.0,"y":3.0}}}),
        )?;
        let before = fs::read(&file)?;
        assert!(
            layout
                .apply(
                    &file,
                    &json!({"action":"save","points":{"local":{"x":2e7,"y":0}}})
                )
                .is_err()
        );
        assert_eq!(before, fs::read(&file)?);
        let stored = Layout::default().apply(&file, &json!({}))?;
        assert_eq!(stored["host:alpha"]["y"], -14.);
        assert_eq!(stored["host:beta"]["x"], 12.);
        assert_eq!(stored["local"]["x"], 23.);
        assert_eq!(layout.apply(&file, &json!({"action":"reset"}))?, json!({}));
        assert!(!dir.path().join("workspace.json").exists());
        Ok(())
    }
}
