//! Wdeck host application (Windows + macOS) built with Tauri v2.
//!
//! The web UI lives in `ui/`; this crate keeps the serial protocol
//! (`protocol`), OS integration (`platform`) and the deck profile (`state`).

mod device;
mod platform;
mod protocol;
mod state;

use std::sync::Mutex;
use std::time::Duration;

use tauri::{Manager, State};

use device::{PortInfo, ProbeResult};
use state::{AppState, KeyConfig, UiState};

type SharedState = Mutex<AppState>;

fn with_state<T>(
    state: &State<'_, SharedState>,
    f: impl FnOnce(&mut AppState) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = state.lock().map_err(|_| "state lock poisoned".to_string())?;
    f(&mut guard)
}

fn save_and_snapshot(state: &mut AppState) -> Result<UiState, String> {
    state.save().map_err(|e| e.to_string())?;
    Ok(state.ui_state())
}

#[tauri::command]
fn app_info(state: State<'_, SharedState>) -> Result<serde_json::Value, String> {
    with_state(&state, |s| {
        Ok(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "platform": s.platform_name,
            "default_baud": protocol::DEFAULT_BAUD,
            "manual_port": s.config.manual_port(),
        }))
    })
}

#[tauri::command]
async fn list_ports() -> Result<Vec<PortInfo>, String> {
    tauri::async_runtime::spawn_blocking(device::list_ports)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn probe_port(port: String) -> ProbeResult {
    tauri::async_runtime::spawn_blocking(move || device::probe_port(&port, Duration::from_millis(1500)))
        .await
        .unwrap_or_else(|e| ProbeResult {
            port: String::new(),
            baud: protocol::DEFAULT_BAUD,
            wdeck: false,
            caps: None,
            lines: Vec::new(),
            elapsed_ms: 0,
            error: Some(e.to_string()),
        })
}

#[tauri::command]
fn get_state(state: State<'_, SharedState>) -> Result<UiState, String> {
    with_state(&state, |s| Ok(s.ui_state()))
}

#[tauri::command]
fn select_key(index: Option<usize>, state: State<'_, SharedState>) -> Result<UiState, String> {
    with_state(&state, |s| {
        if let Some(i) = index {
            if i >= protocol::KEY_COUNT {
                return Err(format!("key index {i} is out of range"));
            }
        }
        s.selected_key = index;
        Ok(s.ui_state())
    })
}

/// Creates or updates a key on the current page; `key: null` clears it.
#[tauri::command]
fn update_key(
    index: usize,
    key: Option<KeyConfig>,
    page: Option<String>,
    state: State<'_, SharedState>,
) -> Result<UiState, String> {
    with_state(&state, |s| {
        let page = page.unwrap_or_else(|| s.current_page.clone());
        s.config.set_key(&page, index, key).map_err(|e| e.to_string())?;
        save_and_snapshot(s)
    })
}

#[tauri::command]
fn add_page(state: State<'_, SharedState>) -> Result<UiState, String> {
    with_state(&state, |s| {
        s.current_page = s.config.add_page();
        s.selected_key = None;
        save_and_snapshot(s)
    })
}

#[tauri::command]
fn select_page(page: String, state: State<'_, SharedState>) -> Result<UiState, String> {
    with_state(&state, |s| {
        if !s.config.page_ids().contains(&page) {
            return Err(format!("unknown page {page:?}"));
        }
        s.current_page = page;
        s.selected_key = None;
        Ok(s.ui_state())
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let config_dir = app.path().config_dir().ok();
            let config_path = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("wdeck-rs"))
                .join("config.json");
            let wdeck_config = config_dir.as_deref().map(state::official_wdeck_config);
            let backend = platform::default_backend();
            let loaded = AppState::load(config_path, wdeck_config, backend.name());
            app.manage(Mutex::new(loaded));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_ports,
            probe_port,
            get_state,
            select_key,
            update_key,
            add_page,
            select_page
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wdeck");
}
