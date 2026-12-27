//! Deck profile state, stored in the same JSON shape the official Wdeck App uses
//! (`%APPDATA%\Wdeck\config.json`): each page is an object keyed by key index
//! (`"0"`..`"14"`), keys carry `type`, `color`, `title`, `value` (+ optional fields
//! such as `step`), and settings live under `_`-prefixed keys.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::protocol::{DEFAULT_BAUD, KEY_COUNT};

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

impl KeyConfig {
    pub fn extra_str(&self, key: &str) -> Option<&str> {
        self.extra.get(key).and_then(Value::as_str)
    }

    pub fn extra_u64(&self, key: &str) -> Option<u64> {
        self.extra.get(key).and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_i64().map(|n| n.max(0) as u64))
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    }

    pub fn extra_f64(&self, key: &str) -> Option<f64> {
        self.extra.get(key).and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_i64().map(|n| n as f64))
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    }

    pub fn extra_bool(&self, key: &str) -> bool {
        self.extra
            .get(key)
            .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true" || s == "1")))
            .unwrap_or(false)
    }

    pub fn image_path(&self) -> Option<&str> {
        self.extra_str("image").filter(|s| !s.is_empty())
    }

    pub fn image_b_path(&self) -> Option<&str> {
        self.extra_str("image_b").filter(|s| !s.is_empty())
    }

    pub fn long_press(&self) -> Option<KeyConfig> {
        self.extra
            .get("long_press")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .filter(|k: &KeyConfig| !k.kind.is_empty())
    }

    pub fn toggle_b(&self) -> KeyConfig {
        KeyConfig {
            kind: self
                .extra_str("type_b")
                .filter(|kind| *kind != "toggle")
                .unwrap_or("hotkey")
                .to_owned(),
            color: self
                .extra_str("color_b")
                .unwrap_or("#22c55e")
                .to_owned(),
            title: self
                .extra_str("title_b")
                .unwrap_or("ON")
                .to_owned(),
            value: self.extra_str("value_b").unwrap_or("").to_owned(),
            extra: self
                .extra
                .get("extra_b")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        }
    }

    pub fn steps(&self) -> Vec<MultiStep> {
        self.extra
            .get("steps")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn folder_page(&self) -> String {
        if !self.value.is_empty() {
            self.value.clone()
        } else {
            self.extra_str("page")
                .unwrap_or("folder")
                .to_owned()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MultiStep {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl MultiStep {
    pub fn as_key(&self) -> KeyConfig {
        KeyConfig {
            kind: self.kind.clone(),
            color: String::new(),
            title: String::new(),
            value: self.value.clone(),
            extra: self.extra.clone(),
        }
    }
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
    pub settings: DeviceSettings,
    pub integrations: IntegrationsConfig,
    pub scripts: Vec<ScriptEntry>,
    pub auto_switch: bool,
    pub auto_profiles: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UiPage {
    pub id: String,
    pub name: String,
    pub keys: Vec<Option<KeyConfig>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceSettings {
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    #[serde(default = "default_true")]
    pub cancel_calib: bool,
    #[serde(default = "default_baud")]
    pub baud: u32,
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    #[serde(default)]
    pub manual_port: String,
    #[serde(default)]
    pub grid_dx: i16,
    #[serde(default)]
    pub grid_dy: i16,
    /// `usb` or `wifi`.
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default = "default_wifi_host")]
    pub wifi_host: String,
    #[serde(default = "default_wifi_port")]
    pub wifi_port: u16,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            auto_connect: true,
            cancel_calib: true,
            baud: DEFAULT_BAUD,
            brightness: 255,
            manual_port: String::new(),
            grid_dx: 0,
            grid_dy: 0,
            transport: default_transport(),
            wifi_host: default_wifi_host(),
            wifi_port: default_wifi_port(),
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_baud() -> u32 {
    DEFAULT_BAUD
}
fn default_brightness() -> u8 {
    255
}
fn default_transport() -> String {
    "usb".into()
}
fn default_wifi_host() -> String {
    crate::protocol::DEFAULT_WIFI_HOST.into()
}
fn default_wifi_port() -> u16 {
    crate::protocol::DEFAULT_WIFI_PORT
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IntegrationsConfig {
    #[serde(default)]
    pub obs_host: String,
    #[serde(default = "default_obs_port")]
    pub obs_port: u16,
    #[serde(default)]
    pub obs_password: String,
    #[serde(default)]
    pub ha_url: String,
    #[serde(default)]
    pub ha_token: String,
    #[serde(default)]
    pub discord_client_id: String,
    #[serde(default)]
    pub discord_client_secret: String,
    #[serde(default)]
    pub discord_token: String,
}

fn default_obs_port() -> u16 {
    4455
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScriptEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: String,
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

    pub fn key(&self, page: &str, index: usize) -> Option<KeyConfig> {
        self.page_keys(page).into_iter().nth(index).flatten()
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
        self.ensure_page(&id, &format!("Page {n}"));
        id
    }

    pub fn ensure_page(&mut self, id: &str, name: &str) {
        if !self.root.contains_key(id) {
            self.root.insert(id.to_owned(), Value::Object(Map::new()));
        }
        let names = self
            .root
            .entry("_page_names")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(names) = names.as_object_mut() {
            names
                .entry(id.to_owned())
                .or_insert_with(|| Value::String(name.to_owned()));
        }
    }

    pub fn rename_page(&mut self, id: &str, name: &str) -> Result<(), StateError> {
        if !self.page_ids().iter().any(|p| p == id) {
            return Err(StateError::UnknownPage(id.to_owned()));
        }
        let names = self
            .root
            .entry("_page_names")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(names) = names.as_object_mut() {
            names.insert(id.to_owned(), Value::String(name.to_owned()));
        }
        Ok(())
    }

    pub fn delete_page(&mut self, id: &str) -> Result<(), StateError> {
        if id == MAIN_PAGE {
            return Err(StateError::UnknownPage("cannot delete the main page".into()));
        }
        if self.root.remove(id).is_none() {
            return Err(StateError::UnknownPage(id.to_owned()));
        }
        if let Some(names) = self.root.get_mut("_page_names").and_then(Value::as_object_mut) {
            names.remove(id);
        }
        Ok(())
    }

    /// Folder pages get a Back key on slot 14 when that slot is empty.
    pub fn ensure_folder_back(&mut self, page: &str) -> Result<(), StateError> {
        self.ensure_page(page, page);
        if self.key(page, KEY_COUNT - 1).is_none() {
            self.set_key(
                page,
                KEY_COUNT - 1,
                Some(KeyConfig {
                    kind: "back".into(),
                    color: "#64748b".into(),
                    title: "BACK".into(),
                    value: String::new(),
                    extra: Map::new(),
                }),
            )?;
        }
        Ok(())
    }

    pub fn manual_port(&self) -> Option<String> {
        self.settings()
            .manual_port
            .chars()
            .any(|c| !c.is_whitespace())
            .then(|| self.settings().manual_port)
            .or_else(|| {
                self.root
                    .get("_manual_port")
                    .and_then(Value::as_str)
                    .filter(|port| !port.is_empty())
                    .map(str::to_owned)
            })
    }

    pub fn settings(&self) -> DeviceSettings {
        self.root
            .get("_wdeck_rs")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_else(|| {
                let mut s = DeviceSettings::default();
                if let Some(port) = self.root.get("_manual_port").and_then(Value::as_str) {
                    s.manual_port = port.to_owned();
                }
                s
            })
    }

    pub fn set_settings(&mut self, settings: &DeviceSettings) {
        if let Ok(value) = serde_json::to_value(settings) {
            self.root.insert("_wdeck_rs".into(), value);
        }
        if settings.manual_port.is_empty() {
            self.root.remove("_manual_port");
        } else {
            self.root
                .insert("_manual_port".into(), Value::String(settings.manual_port.clone()));
        }
    }

    pub fn integrations(&self) -> IntegrationsConfig {
        self.root
            .get("_integrations")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn set_integrations(&mut self, integrations: &IntegrationsConfig) {
        if let Ok(value) = serde_json::to_value(integrations) {
            self.root.insert("_integrations".into(), value);
        }
    }

    pub fn scripts(&self) -> Vec<ScriptEntry> {
        self.root
            .get("_scripts")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn set_scripts(&mut self, scripts: &[ScriptEntry]) {
        if let Ok(value) = serde_json::to_value(scripts) {
            self.root.insert("_scripts".into(), value);
        }
    }

    pub fn auto_switch_enabled(&self) -> bool {
        self.root
            .get("_auto_switch_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub fn set_auto_switch(&mut self, enabled: bool) {
        self.root
            .insert("_auto_switch_enabled".into(), Value::Bool(enabled));
    }

    pub fn auto_profiles(&self) -> Map<String, Value> {
        self.root
            .get("_auto_profiles")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_auto_profile(&mut self, page: &str, app: &str) {
        let profiles = self
            .root
            .entry("_auto_profiles")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(map) = profiles.as_object_mut() {
            if app.is_empty() {
                map.remove(page);
            } else {
                map.insert(page.to_owned(), Value::String(app.to_owned()));
            }
        }
    }
}

pub struct AppState {
    pub config: DeckConfig,
    pub current_page: String,
    pub selected_key: Option<usize>,
    pub config_path: PathBuf,
    pub imported_from_wdeck: bool,
    pub platform_name: &'static str,
    pub page_stack: Vec<String>,
    pub toggle_on: [[bool; KEY_COUNT]; 8],
    pub uploads_dir: PathBuf,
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
        let uploads_dir = config_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("uploads");
        Self {
            config,
            current_page: MAIN_PAGE.into(),
            selected_key: None,
            config_path,
            imported_from_wdeck,
            platform_name,
            page_stack: Vec::new(),
            toggle_on: [[false; KEY_COUNT]; 8],
            uploads_dir,
        }
    }

    pub fn save(&self) -> Result<(), StateError> {
        if let Some(dir) = self.config_path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::create_dir_all(&self.uploads_dir)?;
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
            settings: self.config.settings(),
            integrations: self.config.integrations(),
            scripts: self.config.scripts(),
            auto_switch: self.config.auto_switch_enabled(),
            auto_profiles: self.config.auto_profiles(),
        }
    }

    pub fn export_layout(&self) -> Result<String, StateError> {
        Ok(serde_json::to_string_pretty(&self.config)?)
    }

    pub fn import_layout(&mut self, text: &str) -> Result<(), StateError> {
        let value: Value = serde_json::from_str(text)?;
        let config: DeckConfig = if value.get("pages").is_some() && value.get("main").is_none() {
            flatten_export(&value)?
        } else {
            serde_json::from_value(value)?
        };
        self.config = config;
        if !self.config.page_ids().iter().any(|p| p == &self.current_page) {
            self.current_page = MAIN_PAGE.into();
        }
        self.save()
    }

    pub fn toggle_index(&self) -> usize {
        self.config
            .page_ids()
            .iter()
            .position(|p| p == &self.current_page)
            .unwrap_or(0)
            .min(7)
    }
}

fn flatten_export(value: &Value) -> Result<DeckConfig, StateError> {
    let mut config = DeckConfig::defaults();
    if let Some(pages) = value.get("pages").and_then(Value::as_array) {
        for page in pages {
            let id = page
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(MAIN_PAGE);
            config.ensure_page(id, page.get("name").and_then(Value::as_str).unwrap_or(id));
            if let Some(keys) = page.get("keys").and_then(Value::as_array) {
                for (i, key) in keys.iter().enumerate().take(KEY_COUNT) {
                    if !key.is_null() {
                        let parsed: KeyConfig = serde_json::from_value(key.clone())?;
                        config.set_key(id, i, Some(parsed))?;
                    }
                }
            }
        }
    }
    if let Some(settings) = value.get("settings") {
        config.root.insert("_wdeck_rs".into(), settings.clone());
    }
    Ok(config)
}

/// Location of the official Wdeck App config (never written by this app).
pub fn official_wdeck_config(config_dir: &Path) -> PathBuf {
    config_dir.join("Wdeck").join("config.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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

    #[test]
    fn folder_gets_back_key() {
        let mut config = sample();
        config.ensure_folder_back("folder_media").unwrap();
        let back = config.key("folder_media", 14).unwrap();
        assert_eq!(back.kind, "back");
    }

    #[test]
    fn save_load_and_import_roundtrip() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("wdeck-rs-test-{stamp}"));
        let path = dir.join("config.json");
        let mut state = AppState::load(path.clone(), None, "test");
        state.config = sample();
        state.save().unwrap();

        let loaded = AppState::load(path.clone(), None, "test");
        assert_eq!(loaded.config.manual_port().as_deref(), Some("COM6"));

        let exported = loaded.export_layout().unwrap();
        let mut imported = AppState::load(dir.join("other.json"), None, "test");
        imported.import_layout(&exported).unwrap();
        assert_eq!(
            imported.config.key("main", 0).unwrap().kind,
            "sys_vol_down"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn persists_wifi_target_and_transport() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("wdeck-rs-wifi-{stamp}"));
        let path = dir.join("config.json");
        let mut state = AppState::load(path.clone(), None, "test");
        let mut settings = state.config.settings();
        settings.transport = "wifi".into();
        settings.wifi_host = "wdeck.local".into();
        settings.wifi_port = 8765;
        state.config.set_settings(&settings);
        state.save().unwrap();

        let loaded = AppState::load(path, None, "test");
        let saved = loaded.config.settings();
        assert_eq!(saved.transport, "wifi");
        assert_eq!(saved.wifi_host, "wdeck.local");
        assert_eq!(saved.wifi_port, 8765);
        let _ = fs::remove_dir_all(dir);
    }
}
