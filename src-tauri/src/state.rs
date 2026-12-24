//! Deck profile state, stored in the same JSON shape the official Wdeck App uses
//! (`%APPDATA%\Wdeck\config.json`): each page is an object keyed by key index
//! (`"0"`..`"14"`), keys carry `type`, `color`, `title`, `value` (+ optional fields
//! such as `step`), and settings live under `_`-prefixed keys.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::protocol::KEY_COUNT;

pub const MAIN_PAGE: &str = "main";

/// One key assignment, e.g. `{ "type": "spot_play", "color": "#1db954", "title": "PLAY", "value": "" }`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyConfig {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub value: String,
    /// Fields this app does not model yet (`step`, `image`, `title_b`, ...) are kept as-is.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckConfig {
    #[serde(flatten)]
    pub root: Map<String, Value>,
}

/// State handed to the UI.
#[derive(Clone, Debug, Serialize)]
pub struct UiState {
    pub pages: Vec<UiPage>,
    pub current_page: String,
    pub selected_key: Option<usize>,
    pub platform: String,
    pub config_path: String,
    pub imported_from_wdeck: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct UiPage {
    pub id: String,
    pub name: String,
    pub keys: Vec<Option<KeyConfig>>,
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("key index {0} is outside 0..{KEY_COUNT}")]
    KeyIndex(usize),
    #[error("unknown page {0:?}")]
    UnknownPage(String),
    #[error("config I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("config JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

impl DeckConfig {
    pub fn empty() -> Self {
        let mut root = Map::new();
        root.insert(MAIN_PAGE.into(), Value::Object(Map::new()));
        Self { root }
    }

    /// Defaults matching the official app's `default_config.json`.
    pub fn defaults() -> Self {
        let mut config = Self::empty();
        config.root.insert("folder_apps".into(), Value::Object(Map::new()));
        config.root.insert("_auto_profiles".into(), Value::Object(Map::new()));
        config.root.insert("_auto_switch_enabled".into(), Value::Bool(true));
        config
    }

    fn is_page(name: &str, value: &Value) -> bool {
        !name.starts_with('_') && name != "folder_apps" && value.is_object()
    }

    pub fn page_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .root
            .iter()
            .filter(|(name, value)| Self::is_page(name, value))
            .map(|(name, _)| name.clone())
            .collect();
        // Keep "main" first, the rest in sorted order.
        ids.sort_by_key(|id| (id != MAIN_PAGE, id.clone()));
        ids
    }

    pub fn page_name(&self, id: &str) -> String {
        self.root
            .get("_page_names")
            .and_then(|names| names.get(id))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if id == MAIN_PAGE {
                    "Main page".into()
                } else {
                    id.to_owned()
                }
            })
    }

    pub fn page_keys(&self, id: &str) -> Vec<Option<KeyConfig>> {
        let page = self.root.get(id).and_then(Value::as_object);
        (0..KEY_COUNT)
            .map(|index| {
                page.and_then(|page| page.get(&index.to_string()))
                    .and_then(|value| serde_json::from_value::<KeyConfig>(value.clone()).ok())
            })
            .collect()
    }

    pub fn set_key(
        &mut self,
        page: &str,
        index: usize,
        key: Option<KeyConfig>,
    ) -> Result<(), StateError> {
        if index >= KEY_COUNT {
            return Err(StateError::KeyIndex(index));
        }
        let entry = self
            .root
            .get_mut(page)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| StateError::UnknownPage(page.to_owned()))?;
        match key {
            Some(key) if !key.kind.is_empty() => {
                entry.insert(index.to_string(), serde_json::to_value(key)?);
            }
            _ => {
                entry.remove(&index.to_string());
            }
        }
        Ok(())
    }

    /// Adds an empty page and returns its id.
    pub fn add_page(&mut self) -> String {
        let count = self.page_ids().len();
        let mut n = count + 1;
        let id = loop {
            let candidate = format!("page_{n}");
            if !self.root.contains_key(&candidate) {
                break candidate;
            }
            n += 1;
        };
        self.root.insert(id.clone(), Value::Object(Map::new()));
        let names = self
            .root
            .entry("_page_names")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(names) = names.as_object_mut() {
            names.insert(id.clone(), Value::String(format!("Page {n}")));
        }
        id
    }

    pub fn manual_port(&self) -> Option<String> {
        self.root
            .get("_manual_port")
            .and_then(Value::as_str)
            .filter(|port| !port.is_empty())
            .map(str::to_owned)
    }
}

pub struct AppState {
    pub config: DeckConfig,
    pub current_page: String,
    pub selected_key: Option<usize>,
    pub config_path: PathBuf,
    pub imported_from_wdeck: bool,
    pub platform_name: &'static str,
}

impl AppState {
    pub fn load(
        config_path: PathBuf,
        wdeck_config: Option<PathBuf>,
        platform_name: &'static str,
    ) -> Self {
        let mut imported_from_wdeck = false;
        let config = if let Ok(text) = fs::read_to_string(&config_path) {
            serde_json::from_str(&text).unwrap_or_else(|_| DeckConfig::defaults())
        } else if let Some(source) = wdeck_config.filter(|p| p.is_file()) {
            // First start: begin from a copy of the official Wdeck profile (read-only).
            match fs::read_to_string(source)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
            {
                Some(config) => {
                    imported_from_wdeck = true;
                    config
                }
                None => DeckConfig::defaults(),
            }
        } else {
            DeckConfig::defaults()
        };
        Self {
            config,
            current_page: MAIN_PAGE.into(),
            selected_key: None,
            config_path,
            imported_from_wdeck,
            platform_name,
        }
    }

    pub fn save(&self) -> Result<(), StateError> {
        if let Some(dir) = self.config_path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&self.config)?;
        fs::write(&self.config_path, text)?;
        Ok(())
    }

    pub fn ui_state(&self) -> UiState {
        let pages = self
            .config
            .page_ids()
            .into_iter()
            .map(|id| UiPage {
                name: self.config.page_name(&id),
                keys: self.config.page_keys(&id),
                id,
            })
            .collect();
        UiState {
            pages,
            current_page: self.current_page.clone(),
            selected_key: self.selected_key,
            platform: self.platform_name.to_owned(),
            config_path: self.config_path.display().to_string(),
            imported_from_wdeck: self.imported_from_wdeck,
        }
    }
}

/// Location of the official Wdeck App config (never written by this app).
pub fn official_wdeck_config(config_dir: &Path) -> PathBuf {
    config_dir.join("Wdeck").join("config.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DeckConfig {
        serde_json::from_str(
            r##"{
                "main": { "0": { "color": "#f59e0b", "title": "VOL-", "type": "sys_vol_down", "value": "", "step": 5 } },
                "folder_apps": {},
                "_page_names": {},
                "_manual_port": "COM6"
            }"##,
        )
        .unwrap()
    }

    #[test]
    fn reads_official_config_shape() {
        let config = sample();
        assert_eq!(config.page_ids(), vec!["main".to_string()]);
        assert_eq!(config.page_name("main"), "Main page");
        let keys = config.page_keys("main");
        assert_eq!(keys.len(), KEY_COUNT);
        let key = keys[0].as_ref().unwrap();
        assert_eq!(key.kind, "sys_vol_down");
        assert_eq!(key.extra.get("step"), Some(&Value::from(5)));
        assert!(keys[1].is_none());
        assert_eq!(config.manual_port().as_deref(), Some("COM6"));
    }

    #[test]
    fn updates_keys_and_keeps_unknown_fields() {
        let mut config = sample();
        let mut key = config.page_keys("main")[0].clone().unwrap();
        key.title = "QUIET".into();
        config.set_key("main", 0, Some(key)).unwrap();
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(saved["main"]["0"]["title"], "QUIET");
        assert_eq!(saved["main"]["0"]["step"], 5);

        config.set_key("main", 0, None).unwrap();
        assert!(config.page_keys("main")[0].is_none());
        assert!(config.set_key("main", KEY_COUNT, None).is_err());
        assert!(config.set_key("nope", 0, None).is_err());
    }

    #[test]
    fn adds_pages() {
        let mut config = sample();
        let id = config.add_page();
        assert_eq!(id, "page_2");
        assert_eq!(
            config.page_ids(),
            vec!["main".to_string(), "page_2".to_string()]
        );
        assert_eq!(config.page_name("page_2"), "Page 2");
    }
}
