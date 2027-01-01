//! All persisted settings: one JSON file in %APPDATA%\BalkanRadio.
use crate::{l10n::LANGUAGES, stations::REGIONS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, fs};

/// The settings on disk are intact but unknown to this run, so save() must not replace them.
static NOT_LOADED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// "classic" | "modern" | "cyber" | "abstract"
    pub design: String,
    /// "system" | "light" | "dark"
    pub theme_mode: String,
    /// "system" or a code of l10n::LANGUAGES
    pub language: String,
    pub favorites: BTreeSet<String>,
    pub disabled_regions: BTreeSet<String>,
    pub power_saving: bool,
    pub auto_open_player: bool,
    pub stop_x: bool,
    /// 0.0..=1.0
    pub volume: f32,
    pub last_station: Option<String>,
    /// "Later" silences this version; a newer one still asks.
    pub skipped_update: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            design: "classic".into(),
            theme_mode: "system".into(),
            language: "system".into(),
            favorites: BTreeSet::new(),
            disabled_regions: BTreeSet::new(),
            power_saving: false,
            auto_open_player: true,
            stop_x: false,
            volume: 0.8,
            last_station: None,
            skipped_update: None,
        }
    }
}

/// %APPDATA%\BalkanRadio, created if missing. BALKAN_RADIO_DATA overrides it for tests.
pub fn data_dir() -> io::Result<PathBuf> {
    let dir = match env::var_os("BALKAN_RADIO_DATA") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(
            env::var_os("APPDATA")
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?,
        )
        .join("BalkanRadio"),
    };
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Readers see the old file or the new one, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

impl Prefs {
    /// Defaults when missing; an unreadable file is kept aside as .bak, never overwritten.
    pub fn load() -> Self {
        data_dir()
            .and_then(|dir| Self::load_from(&dir.join("prefs.json")))
            .unwrap_or_else(|_| {
                NOT_LOADED.store(true, Ordering::Relaxed);
                Self::default()
            })
    }

    /// Atomic (temp file + rename). The UI shows msgStorageError on Err.
    pub fn save(&self) -> io::Result<()> {
        if NOT_LOADED.load(Ordering::Relaxed) {
            return Err(io::Error::other("the saved settings could not be read"));
        }
        write_atomic(
            &data_dir()?.join("prefs.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }

    /// Err when the file could be neither read nor moved aside.
    fn load_from(path: &Path) -> io::Result<Self> {
        let mut read = fs::read(path);
        // Antivirus, backup and sync tools hold a file for a moment.
        for _ in 0..5 {
            if !matches!(&read, Err(e) if e.kind() != io::ErrorKind::NotFound) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            read = fs::read(path);
        }
        let parsed = match read {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => None,
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes).ok(),
        };
        if let Some(prefs) = parsed {
            return Ok(prefs.sanitized());
        }
        fs::rename(path, path.with_extension("json.bak"))?;
        Ok(Self::default())
    }

    fn sanitized(mut self) -> Self {
        let default = Self::default();
        if !["classic", "modern", "cyber", "abstract"].contains(&self.design.as_str()) {
            self.design = default.design;
        }
        if !["system", "light", "dark"].contains(&self.theme_mode.as_str()) {
            self.theme_mode = default.theme_mode;
        }
        if self.language != "system" && !LANGUAGES.contains(&self.language.as_str()) {
            self.language = default.language;
        }
        self.disabled_regions
            .retain(|r| REGIONS.contains(&r.as_str()));
        // At least one region must stay enabled.
        if self.disabled_regions.len() == REGIONS.len() {
            self.disabled_regions.clear();
        }
        self.volume = self.volume.clamp(0.0, 1.0);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn round_trip_sanitize_and_backup() {
        let dir = env::temp_dir().join(format!("balkan-prefs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        assert_eq!(Prefs::load_from(&path).unwrap(), Prefs::default());

        let prefs = Prefs {
            design: "cyber".into(),
            favorites: ["http://a".to_string()].into(),
            volume: 0.25,
            ..Prefs::default()
        };
        for _ in 0..2 {
            write_atomic(&path, &serde_json::to_vec(&prefs).unwrap()).unwrap();
        }
        assert_eq!(Prefs::load_from(&path).unwrap(), prefs);

        fs::write(&path, r#"{"design":"bold","theme_mode":"x","language":"de","volume":7,"stop_x":true,"disabled_regions":["Serbia","Mars"]}"#).unwrap();
        let loaded = Prefs::load_from(&path).unwrap();
        let expected = Prefs {
            volume: 1.0,
            stop_x: true,
            disabled_regions: ["Serbia".to_string()].into(),
            ..Prefs::default()
        };
        assert_eq!(loaded, expected);

        // Another program has the file open exclusively.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(Prefs::load_from(&path).is_err());
        drop(held);
        assert_eq!(Prefs::load_from(&path).unwrap(), expected);

        fs::write(&path, "{broken").unwrap();
        assert_eq!(Prefs::load_from(&path).unwrap(), Prefs::default());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(dir.join("prefs.json.bak")).unwrap(),
            "{broken"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
