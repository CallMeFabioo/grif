//! A short local history of files Grif actually published. Never index the user's folder.

use std::path::{Path, PathBuf};

const LIMIT: usize = 5;

pub struct Recent {
    file: PathBuf,
    paths: Vec<PathBuf>,
}

impl Recent {
    pub fn load(config: &Path) -> Self {
        let file = config.with_extension("recent.json");
        let mut paths = Vec::new();
        if let Ok(bytes) = std::fs::read(&file)
            && let Ok(saved) = serde_json::from_slice::<Vec<PathBuf>>(&bytes)
        {
            for path in saved {
                if path.is_absolute()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
                    && !paths.contains(&path)
                    && path.is_file()
                {
                    paths.push(path);
                    if paths.len() == LIMIT {
                        break;
                    }
                }
            }
        }
        Self { file, paths }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn update(&mut self, old: Option<&Path>, new: Option<&Path>) {
        self.paths
            .retain(|p| Some(p.as_path()) != old && Some(p.as_path()) != new);
        if let Some(path) = new {
            self.paths.insert(0, path.to_path_buf());
            self.paths.truncate(LIMIT);
        } else if old.is_none() {
            self.paths.clear();
        }
        if let Err(error) = self.save() {
            eprintln!("Could not save recent recordings: {error}");
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let temp = self.file.with_extension("json.tmp");
        std::fs::write(&temp, serde_json::to_vec(&self.paths)?)?;
        std::fs::rename(temp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn stale_files_disappear_and_clearing_history_keeps_the_recordings() {
        let dir = std::env::temp_dir().join(format!("grif-recent-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.json");
        let mut recent = Recent::load(&cfg);
        let files = (0..7)
            .map(|i| dir.join(format!("{i}.gif")))
            .collect::<Vec<_>>();
        for path in &files {
            fs::write(path, []).unwrap();
            recent.update(None, Some(path));
        }
        fs::remove_file(&files[5]).unwrap();
        let mut recent = Recent::load(&cfg);
        assert_eq!(
            recent.paths(),
            &[
                files[6].clone(),
                files[4].clone(),
                files[3].clone(),
                files[2].clone()
            ]
        );
        recent.update(None, None);
        assert!(Recent::load(&cfg).paths().is_empty());
        assert!(files[6].exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
