//! Persistent selection geometry. A display handle is valid only for the running
//! process, so reopening a favorite resolves the display and asks the user to confirm.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::geometry::{MonitorGeometry, MonitorRect, validate_masks};

pub const LIMIT: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    pub monitor: MonitorGeometry,
    pub rect: MonitorRect,
    pub masks: Vec<MonitorRect>,
}

impl Favorite {
    pub fn validate(&self, current: MonitorGeometry, max: (u32, u32)) -> Result<(), String> {
        if current != self.monitor || !self.rect.fits(current.size) {
            return Err("This display has changed. Select the area again.".into());
        }
        self.rect.validate_size(max).map_err(|e| e.to_string())?;
        validate_masks(self.rect, &self.masks)
    }

    pub fn label(&self) -> String {
        let area = self.monitor.to_desktop(self.rect);
        let mut label = format!("{} × {} at {}, {}", area.w, area.h, area.x, area.y);
        if !self.masks.is_empty() {
            label.push_str(" · Masked");
        }
        label
    }
}

pub struct Favorites {
    file: PathBuf,
    pub items: Vec<Favorite>,
}

impl Favorites {
    pub fn load(config: &Path) -> Self {
        let file = config.with_extension("favorites.json");
        let mut items = Vec::new();
        if std::fs::metadata(&file).is_ok_and(|m| m.len() <= 64 * 1024)
            && let Ok(data) = std::fs::read(&file)
            && let Ok(list) = serde_json::from_slice::<Vec<Favorite>>(&data)
        {
            for item in list {
                let m = item.monitor;
                if !(0.25..=8.0).contains(&m.scale)
                    || m.size.0 > 65535
                    || m.size.1 > 65535
                    || m.origin.0.checked_add_unsigned(m.size.0).is_none()
                    || m.origin.1.checked_add_unsigned(m.size.1).is_none()
                    || item.validate(m, (7680, 4320)).is_err()
                    || items.contains(&item)
                {
                    continue;
                }
                items.push(item);
                if items.len() == LIMIT {
                    break;
                }
            }
        }
        Self { file, items }
    }

    /// Replace the selected favorite, add a new one, unstar it, or clear the list.
    /// Save whole regions including their masks in one atomic update.
    pub fn update(&mut self, old: Option<usize>, new: Option<Favorite>) -> Result<(), String> {
        let mut items = self.items.clone();
        if let Some(index) = old {
            if index >= items.len() {
                return Err("The favorite no longer exists.".into());
            }
            items.remove(index);
        } else if new.is_none() {
            items.clear();
        }
        if let Some(item) = new {
            item.validate(item.monitor, (7680, 4320))?;
            items.retain(|f| f != &item);
            items.insert(0, item);
            items.truncate(LIMIT);
        }
        if self.items != items {
            let data = serde_json::to_vec(&items).map_err(|e| e.to_string())?;
            let temp = self.file.with_extension("json.tmp");
            std::fs::write(&temp, data)
                .and_then(|()| std::fs::rename(&temp, &self.file))
                .map_err(|e| format!("Could not save favorite regions: {e}"))?;
            self.items = items;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_the_whole_region_or_refuses_an_unsafe_favorite() {
        let dir = std::env::temp_dir().join(format!("grif-favorites-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.json");
        let mut favorites = Favorites::load(&cfg);
        let monitor = MonitorGeometry {
            origin: (-1920, 30),
            size: (1920, 1080),
            scale: 1.25,
        };
        let mut entry = Favorite {
            monitor,
            rect: MonitorRect {
                x: 50,
                y: 29,
                w: 320,
                h: 180,
            },
            masks: vec![MonitorRect {
                x: 12,
                y: 0,
                w: 308,
                h: 30,
            }],
        };
        favorites.update(None, Some(entry.clone())).unwrap();
        let mut restored = Favorites::load(&cfg);
        assert_eq!(restored.items, std::slice::from_ref(&entry));
        assert!(
            restored.items[0]
                .validate(
                    MonitorGeometry {
                        scale: 1.5,
                        ..monitor
                    },
                    (1920, 1200)
                )
                .is_err()
        );
        entry.rect.x = 200;
        restored.update(Some(0), Some(entry.clone())).unwrap();
        assert_eq!(Favorites::load(&cfg).items, std::slice::from_ref(&entry));
        entry.masks[0].x = u32::MAX;
        std::fs::write(&restored.file, serde_json::to_vec(&[entry]).unwrap()).unwrap();
        assert!(Favorites::load(&cfg).items.is_empty());
        std::fs::remove_file(&restored.file).unwrap();
        let _ = std::fs::remove_dir(dir);
    }
}
