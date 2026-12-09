//! Built-in presets plus the user's own (`<data>/presets/*.json`).

use crate::settings::write_atomic;
use resona_engine::{builtin_presets, EngineParams, Preset};
use std::path::PathBuf;

pub struct PresetStore {
    dir: PathBuf,
    user: Vec<Preset>,
}

pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-');
    if s.is_empty() {
        "preset".into()
    } else {
        s.chars().take(40).collect()
    }
}

impl PresetStore {
    pub fn open(dir: PathBuf) -> Self {
        let mut user = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("json") {
                    continue;
                }
                match std::fs::read_to_string(&p)
                    .map_err(anyhow::Error::from)
                    .and_then(|s| Preset::from_json(&s))
                {
                    Ok(mut pr) => {
                        pr.builtin = false;
                        if !builtin_presets().iter().any(|b| b.id == pr.id) {
                            user.push(pr);
                        }
                    }
                    Err(err) => log::warn!("skipping preset {}: {err:#}", p.display()),
                }
            }
        }
        user.sort_by_key(|p| p.name.to_lowercase());
        Self { dir, user }
    }

    pub fn all(&self) -> Vec<Preset> {
        let mut v = builtin_presets();
        v.extend(self.user.iter().cloned());
        v
    }

    pub fn get(&self, id: &str) -> Option<Preset> {
        self.all().into_iter().find(|p| p.id == id)
    }

    /// Save (or overwrite) a user preset; returns its id.
    pub fn save(&mut self, name: &str, params: EngineParams) -> anyhow::Result<String> {
        let name = name.trim();
        anyhow::ensure!(
            !name.is_empty() && name.chars().count() <= 40,
            "preset name must be 1–40 characters"
        );
        let id = format!("user-{}", slug(name));
        let p = Preset {
            id: id.clone(),
            name: name.into(),
            description: "Your preset".into(),
            builtin: false,
            params: EngineParams {
                bypass_all: false,
                ..params.sanitized()
            },
        };
        write_atomic(&self.dir.join(format!("{id}.json")), p.to_json().as_bytes())?;
        self.user.retain(|x| x.id != id);
        self.user.push(p);
        self.user.sort_by_key(|p| p.name.to_lowercase());
        Ok(id)
    }

    pub fn delete(&mut self, id: &str) -> anyhow::Result<()> {
        anyhow::ensure!(id.starts_with("user-"), "built-in presets can't be deleted");
        let before = self.user.len();
        self.user.retain(|x| x.id != id);
        if self.user.len() != before {
            let _ = std::fs::remove_file(self.dir.join(format!("{id}.json")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("My Café  preset!"), "my-caf-preset");
        assert_eq!(slug("***"), "preset");
    }

    #[test]
    fn save_reload_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = PresetStore::open(dir.path().to_path_buf());
        let n = s.all().len();
        let p = EngineParams {
            atten_limit_db: 44.0,
            bypass_all: true,
            ..Default::default()
        };
        let id = s.save("Kitchen", p).unwrap();
        let s2 = PresetStore::open(dir.path().to_path_buf());
        let got = s2.get(&id).unwrap();
        assert_eq!(got.params.atten_limit_db, 44.0);
        assert!(!got.params.bypass_all, "bypass is never stored in a preset");
        assert_eq!(s2.all().len(), n + 1);
        let mut s2 = s2;
        assert!(s2.delete("cafe").is_err());
        s2.delete(&id).unwrap();
        assert_eq!(PresetStore::open(dir.path().to_path_buf()).all().len(), n);
    }
}
