//! Wdeck host application (Windows + macOS) built with Tauri v2.
//!
//! The web UI lives in `ui/`; this crate keeps the serial protocol
//! (`protocol`), OS integration (`platform`) and the deck profile (`state`).

mod actions;
mod device;
mod firmware;
mod integrations;
mod platform;
mod protocol;
mod runtime;
mod state;
mod transport;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use tauri::{Manager, State};

use device::{PortInfo, ProbeResult};
use firmware::{FlashProgress, FlashStage, FirmwareInfo};
use runtime::{Host, HostSnapshot, SharedHost};
use state::{
    AppState, DeviceSettings, IntegrationsConfig, KeyConfig, ScriptEntry, UiState,
};

fn with_host<T>(
    host: &State<'_, SharedHost>,
    f: impl FnOnce(&mut Host) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = host.lock().map_err(|_| "host lock poisoned".to_string())?;
    f(&mut guard)
}

#[tauri::command]
fn app_info(host: State<'_, SharedHost>) -> Result<serde_json::Value, String> {
    with_host(&host, |h| {
        Ok(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "platform": h.state.platform_name,
            "default_baud": protocol::DEFAULT_BAUD,
            "supported_bauds": protocol::SUPPORTED_BAUDS,
            "manual_port": h.state.config.manual_port(),
            "default_wifi_host": protocol::DEFAULT_WIFI_HOST,
            "default_wifi_port": protocol::DEFAULT_WIFI_PORT,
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
fn get_state(host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| Ok(h.state.ui_state()))
}

#[tauri::command]
fn get_snapshot(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| Ok(h.snapshot()))
}

#[tauri::command]
fn select_key(index: Option<usize>, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        if let Some(i) = index {
            if i >= protocol::KEY_COUNT {
                return Err(format!("key index {i} is out of range"));
            }
        }
        h.state.selected_key = index;
        Ok(h.state.ui_state())
    })
}

/// Creates or updates a key on the current page; `key: null` clears it.
#[tauri::command]
fn update_key(
    index: usize,
    key: Option<KeyConfig>,
    page: Option<String>,
    host: State<'_, SharedHost>,
) -> Result<UiState, String> {
    with_host(&host, |h| {
        let page = page.unwrap_or_else(|| h.state.current_page.clone());
        if let Some(ref key) = key {
            if key.kind == "folder" {
                let folder = key.folder_page();
                h.state
                    .config
                    .ensure_folder_back(&folder)
                    .map_err(|e| e.to_string())?;
            }
        }
        h.state
            .config
            .set_key(&page, index, key)
            .map_err(|e| e.to_string())?;
        h.state.save().map_err(|e| e.to_string())?;
        let _ = h.render_deck();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn add_page(host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state.current_page = h.state.config.add_page();
        h.state.selected_key = None;
        h.state.page_stack.clear();
        h.state.save().map_err(|e| e.to_string())?;
        let _ = h.render_deck();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn select_page(page: String, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        if !h.state.config.page_ids().contains(&page) {
            return Err(format!("unknown page {page:?}"));
        }
        h.state.current_page = page;
        h.state.selected_key = None;
        let _ = h.render_deck();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn rename_page(page: String, name: String, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state
            .config
            .rename_page(&page, &name)
            .map_err(|e| e.to_string())?;
        h.state.save().map_err(|e| e.to_string())?;
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn delete_page(page: String, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state
            .config
            .delete_page(&page)
            .map_err(|e| e.to_string())?;
        if h.state.current_page == page {
            h.state.current_page = state::MAIN_PAGE.into();
        }
        h.state.save().map_err(|e| e.to_string())?;
        let _ = h.render_deck();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn connect_device(port: String, host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        let mut settings = h.state.config.settings();
        settings.manual_port = port.clone();
        h.state.config.set_settings(&settings);
        h.state.save().map_err(|e| e.to_string())?;
        h.connect(port)?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn connect_wifi(target: String, host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        let (wifi_host, wifi_port) = protocol::parse_wifi_target(&target)?;
        h.connect_wifi(wifi_host, wifi_port)?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn wifi_status(host: State<'_, SharedHost>) -> Result<String, String> {
    with_host(&host, |h| h.wifi_status())
}

#[tauri::command]
fn wifi_set(ssid: String, password: String, host: State<'_, SharedHost>) -> Result<String, String> {
    with_host(&host, |h| h.wifi_set(&ssid, &password))
}

#[tauri::command]
fn wifi_clear(host: State<'_, SharedHost>) -> Result<String, String> {
    with_host(&host, |h| h.wifi_clear())
}

#[tauri::command]
fn disconnect_device(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.disconnect()?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn auto_connect(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.auto_connect()?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn device_status(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| Ok(h.snapshot()))
}

#[tauri::command]
fn send_serial(line: String, host: State<'_, SharedHost>) -> Result<(), String> {
    with_host(&host, |h| match line.trim() {
        "RESET" => h.send_command(protocol::Command::Reset),
        "TEST" => h.send_command(protocol::Command::Test),
        "HW_INFO" => h.send_command(protocol::Command::HwInfo),
        "WIFI_STATUS" => h.send_command(protocol::Command::WifiStatus),
        "WIFI_CLEAR" => h.send_command(protocol::Command::WifiClear),
        other => h.send_raw(other),
    })
}

#[tauri::command]
fn set_brightness(value: u8, host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.set_brightness(value)?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn save_settings(settings: DeviceSettings, host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.apply_settings(settings)?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn start_calibration(host: State<'_, SharedHost>) -> Result<(), String> {
    with_host(&host, |h| h.send_command(protocol::Command::Calib))
}

#[tauri::command]
fn cancel_calibration(host: State<'_, SharedHost>) -> Result<(), String> {
    with_host(&host, |h| h.send_command(protocol::Command::CalibCancel))
}

#[tauri::command]
fn resend_images(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.resend_images()?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn trigger_key(index: u8, host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        if usize::from(index) >= protocol::KEY_COUNT {
            return Err("key index out of range".into());
        }
        h.trigger_ui_key(index);
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn save_key_image(
    index: usize,
    filename: String,
    data_base64: String,
    slot: Option<String>,
    host: State<'_, SharedHost>,
) -> Result<UiState, String> {
    with_host(&host, |h| {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_base64.trim())
            .map_err(|e| format!("invalid image data: {e}"))?;
        let path = h.store_upload(&filename, &bytes)?;
        let page = h.state.current_page.clone();
        let mut key = h
            .state
            .config
            .key(&page, index)
            .ok_or_else(|| "select a key before uploading a picture".to_string())?;
        let field = if slot.as_deref() == Some("b") {
            "image_b"
        } else {
            "image"
        };
        key.extra
            .insert(field.into(), serde_json::Value::String(path));
        h.state
            .config
            .set_key(&page, index, Some(key))
            .map_err(|e| e.to_string())?;
        h.state.save().map_err(|e| e.to_string())?;
        let _ = h.resend_images();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn export_layout(host: State<'_, SharedHost>) -> Result<String, String> {
    with_host(&host, |h| h.state.export_layout().map_err(|e| e.to_string()))
}

#[tauri::command]
fn import_layout(text: String, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state.import_layout(&text).map_err(|e| e.to_string())?;
        h.reload_integrations();
        let _ = h.render_deck();
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn save_integrations(
    integrations: IntegrationsConfig,
    host: State<'_, SharedHost>,
) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.apply_integrations(integrations)?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn connect_obs(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.connect_obs()?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn connect_ha(host: State<'_, SharedHost>) -> Result<HostSnapshot, String> {
    with_host(&host, |h| {
        h.connect_ha()?;
        Ok(h.snapshot())
    })
}

#[tauri::command]
fn save_scripts(scripts: Vec<ScriptEntry>, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.save_scripts(scripts)?;
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn set_auto_profile(
    page: String,
    app: String,
    host: State<'_, SharedHost>,
) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state.config.set_auto_profile(&page, &app);
        h.state.save().map_err(|e| e.to_string())?;
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn set_auto_switch(enabled: bool, host: State<'_, SharedHost>) -> Result<UiState, String> {
    with_host(&host, |h| {
        h.state.config.set_auto_switch(enabled);
        h.state.save().map_err(|e| e.to_string())?;
        Ok(h.state.ui_state())
    })
}

#[tauri::command]
fn firmware_info() -> Result<FirmwareInfo, String> {
    firmware::firmware_info()
}

#[tauri::command]
async fn flash_firmware(
    app: tauri::AppHandle,
    host: State<'_, SharedHost>,
    port: String,
    erase_all: bool,
    reconnect: bool,
    custom_bin_base64: Option<String>,
    flash_baud: Option<u32>,
) -> Result<HostSnapshot, String> {
    use tauri::Emitter;

    let port = port.trim().to_string();
    if port.is_empty() {
        return Err("Pick a serial port before flashing.".into());
    }
    let _guard = firmware::FlashGuard::acquire()?;
    let flash_baud = firmware::normalize_flash_baud(flash_baud.unwrap_or(firmware::FLASH_BAUD))?;
    let plan = match custom_bin_base64.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(data) => firmware::custom_plan(firmware::decode_custom_bin(data)?, erase_all)?,
        None => firmware::bundled_plan(erase_all)?,
    };

    let mut stage = FlashStage::Idle;
    let emit = |stage: &mut FlashStage, progress: FlashProgress| {
        if stage.can_transition(progress.stage) || progress.stage == *stage {
            *stage = progress.stage;
        }
        let _ = app.emit("firmware-flash-progress", progress);
    };
    emit(
        &mut stage,
        FlashProgress {
            stage: FlashStage::Disconnecting,
            percent: 2,
            message: format!("Releasing {port} before flashing"),
            log: Some(format!("Disconnecting any open session on {port}")),
        },
    );

    with_host(&host, |h| h.disconnect())?;
    tokio_sleep(Duration::from_millis(350)).await;

    let flash_port = port.clone();
    let flash_result = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        move || {
            firmware::flash_plan(&flash_port, &plan, flash_baud, |progress| {
                let _ = app.emit("firmware-flash-progress", progress);
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Err(fail) = flash_result {
        emit(
            &mut stage,
            FlashProgress {
                stage: FlashStage::Error,
                percent: fail.percent,
                message: fail.summary.clone(),
                log: Some(fail.detail),
            },
        );
        return Err(fail.summary);
    }

    if reconnect {
        emit(
            &mut stage,
            FlashProgress {
                stage: FlashStage::Reconnecting,
                percent: 98,
                message: format!("Reconnecting to {port}"),
                log: Some(format!("Waiting for the deck to boot on {port}")),
            },
        );
        tokio_sleep(Duration::from_millis(1800)).await;
        let _ = with_host(&host, |h| h.connect(port.clone()));
    }

    emit(
        &mut stage,
        FlashProgress {
            stage: FlashStage::Done,
            percent: 100,
            message: "Firmware flash finished".into(),
            log: Some("After flashing, save Wi-Fi credentials in the Wi-Fi section.".into()),
        },
    );

    with_host(&host, |h| Ok(h.snapshot()))
}

async fn tokio_sleep(duration: Duration) {
    tauri::async_runtime::spawn_blocking(move || std::thread::sleep(duration))
        .await
        .ok();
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
            let (tx, rx) = std::sync::mpsc::channel();
            let host = Arc::new(Mutex::new(Host::new(loaded, tx)));
            {
                let mut guard = host.lock().expect("host");
                let _ = guard.auto_connect();
            }
            runtime::spawn_event_loop(app.handle().clone(), host.clone(), rx);
            app.manage(host);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_ports,
            probe_port,
            get_state,
            get_snapshot,
            select_key,
            update_key,
            add_page,
            select_page,
            rename_page,
            delete_page,
            connect_device,
            connect_wifi,
            wifi_status,
            wifi_set,
            wifi_clear,
            disconnect_device,
            auto_connect,
            device_status,
            send_serial,
            set_brightness,
            save_settings,
            start_calibration,
            cancel_calibration,
            resend_images,
            trigger_key,
            save_key_image,
            export_layout,
            import_layout,
            save_integrations,
            connect_obs,
            connect_ha,
            save_scripts,
            set_auto_profile,
            set_auto_switch,
            firmware_info,
            flash_firmware
        ])
        .run(tauri::generate_context!())
        .expect("error while running Wdeck");
}
