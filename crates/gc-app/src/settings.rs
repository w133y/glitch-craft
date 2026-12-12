//! App settings kept between runs (`settings.json` in the config folder): the UI language.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Language code (`en`, `uk`); empty — the default language.
    pub lang: String,
}

impl Settings {
    pub fn default_file() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("settings.json"))
    }

    pub fn load(file: Option<&Path>) -> Self {
        file.and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// Write the settings; `None` — nowhere (tests).
    pub fn save(&self, file: Option<&Path>) {
        let Some(f) = file else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, serde_json::to_string_pretty(self).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_file() {
        let dir = std::env::temp_dir().join(format!("gc-settings-{}", std::process::id()));
        let f = dir.join("settings.json");
        assert_eq!(Settings::load(Some(&f)), Settings::default());
        let s = Settings { lang: "uk".into() };
        s.save(Some(&f));
        assert_eq!(Settings::load(Some(&f)), s);
        Settings::default().save(None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
