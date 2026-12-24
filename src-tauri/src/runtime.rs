//! Host runtime: owns the profile, serial session, action engine and integrations.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::actions::{ActionEngine, ActionOutcome};
use crate::device;
use crate::integrations::{IntegrationStatus, Integrations};
use crate::platform::{self, PlatformBackend};
use crate::protocol::{self, Caps, Command, DeviceEvent, Rgb};
use crate::protocol::image::{self, EncodedImage};
use crate::state::{
    AppState, DeviceSettings, IntegrationsConfig, KeyConfig, ScriptEntry, UiState,
};
use crate::transport::{DeviceHandle, DeviceStatus, DeviceToHost, HostToDevice};

const LOG_CAP: usize = 400;

#[derive(Clone, Debug, Default, Serialize)]
pub struct LiveKey {
    pub pressed: bool,
    pub label: Option<String>,
    pub level: Option<u8>,
    pub muted: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct HostSnapshot {
    pub ui: UiState,
    pub device: DeviceStatus,
    pub integrations: IntegrationStatus,
    pub live: Vec<LiveKey>,
    pub logs: Vec<String>,
}

pub struct Host {
    pub state: AppState,
    backend: Box<dyn PlatformBackend>,
    integrations: Integrations,
    device: DeviceHandle,
    engine: ActionEngine,
    status: DeviceStatus,
    logs: VecDeque<String>,
    uploaded: HashSet<String>,
    live: Vec<LiveKey>,
    force_resend: bool,
    last_render: String,
    last_autoswitch: Instant,
}

pub type SharedHost = Arc<Mutex<Host>>;

impl Host {
    pub fn new(state: AppState, events: mpsc::Sender<DeviceToHost>) -> Self {
        let backend = platform::default_backend();
        let mut integrations = Integrations::new();
        integrations.apply(&state.config.integrations());
        Self {
            state,
            backend,
            integrations,
            device: DeviceHandle::spawn(events),
            engine: ActionEngine::default(),
            status: DeviceStatus::default(),
            logs: VecDeque::new(),
            uploaded: HashSet::new(),
            live: vec![LiveKey::default(); protocol::KEY_COUNT],
            force_resend: false,
            last_render: String::new(),
            last_autoswitch: Instant::now() - Duration::from_secs(2),
        }
    }

    pub fn snapshot(&self) -> HostSnapshot {
        HostSnapshot {
            ui: self.state.ui_state(),
            device: self.status.clone(),
            integrations: self.integrations.status(),
            live: self.live.clone(),
            logs: self.logs.iter().cloned().collect(),
        }
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        let line = line.into();
        if self.logs.len() >= LOG_CAP {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }

    pub fn connect(&mut self, port: String) -> Result<(), String> {
        let settings = self.state.config.settings();
        self.uploaded.clear();
        self.force_resend = true;
        self.device.send(HostToDevice::Connect {
            port,
            baud: settings.baud,
            cancel_calib: settings.cancel_calib,
        })
    }

    pub fn disconnect(&mut self) -> Result<(), String> {
        self.device.send(HostToDevice::Disconnect)
    }

    pub fn auto_connect(&mut self) -> Result<Option<String>, String> {
        let settings = self.state.config.settings();
        if !settings.auto_connect {
            return Ok(None);
        }
        let ports = device::list_ports()?;
        let picked = if !settings.manual_port.is_empty()
            && ports.iter().any(|p| p.name == settings.manual_port)
        {
            Some(settings.manual_port.clone())
        } else {
            device::preferred_port(&ports).map(|p| p.name.clone())
        };
        if let Some(port) = picked.clone() {
            self.connect(port)?;
        }
        Ok(picked)
    }

    pub fn send_command(&mut self, command: Command) -> Result<(), String> {
        self.device.send(HostToDevice::Command(command))
    }

    pub fn send_raw(&mut self, line: &str) -> Result<(), String> {
        self.send_command(Command::Raw(line.trim().to_owned()))
    }

    pub fn set_brightness(&mut self, value: u8) -> Result<(), String> {
        let mut settings = self.state.config.settings();
        settings.brightness = value;
        self.state.config.set_settings(&settings);
        self.state.save().map_err(|e| e.to_string())?;
        self.device.send(HostToDevice::SetBrightness(value))
    }

    pub fn apply_settings(&mut self, settings: DeviceSettings) -> Result<(), String> {
        self.state.config.set_settings(&settings);
        self.state.save().map_err(|e| e.to_string())?;
        if self.status.connected {
            let _ = self.set_brightness(settings.brightness);
            if settings.grid_dx != 0 || settings.grid_dy != 0 {
                let _ = self.send_command(Command::GridOff {
                    dx: settings.grid_dx,
                    dy: settings.grid_dy,
                });
            }
        }
        Ok(())
    }

    pub fn apply_integrations(&mut self, cfg: IntegrationsConfig) -> Result<IntegrationStatus, String> {
        self.state.config.set_integrations(&cfg);
        self.state.save().map_err(|e| e.to_string())?;
        self.integrations.apply(&cfg);
        Ok(self.integrations.status())
    }

    pub fn connect_obs(&mut self) -> Result<String, String> {
        self.integrations.obs.connect()?;
        Ok(self.integrations.obs.status())
    }

    pub fn connect_ha(&mut self) -> Result<String, String> {
        self.integrations.ha.connect()?;
        Ok(self.integrations.ha.status())
    }

    pub fn save_scripts(&mut self, scripts: Vec<ScriptEntry>) -> Result<(), String> {
        self.state.config.set_scripts(&scripts);
        self.state.save().map_err(|e| e.to_string())
    }

    pub fn store_upload(&mut self, filename: &str, bytes: &[u8]) -> Result<String, String> {
        std::fs::create_dir_all(&self.state.uploads_dir).map_err(|e| e.to_string())?;
        let safe = sanitize_filename(filename);
        let path = self.state.uploads_dir.join(&safe);
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path.display().to_string())
    }

    pub fn handle_device(&mut self, msg: DeviceToHost) -> Option<&'static str> {
        match msg {
            DeviceToHost::Status(status) => {
                let became_ready = status.connected && !self.status.connected;
                self.status = status;
                if became_ready {
                    self.uploaded.clear();
                    self.force_resend = true;
                    let _ = self.render_deck();
                }
                Some("device-status")
            }
            DeviceToHost::Log(line) => {
                self.push_log(line);
                Some("serial-log")
            }
            DeviceToHost::Uploaded { img_id } => {
                self.uploaded.insert(img_id);
                None
            }
            DeviceToHost::UploadFailed { img_id, reason } => {
                self.push_log(format!("upload {img_id} failed: {reason}"));
                Some("serial-log")
            }
            DeviceToHost::Event(event) => self.handle_event(event),
        }
    }

    fn handle_event(&mut self, event: DeviceEvent) -> Option<&'static str> {
        match event {
            DeviceEvent::Touch(id) => {
                self.engine.on_touch(id);
                if let Some(live) = self.live.get_mut(id as usize) {
                    live.pressed = true;
                }
                Some("key-live")
            }
            DeviceEvent::Hold(id) => {
                let outcome = self.engine.on_hold(
                    &mut self.state,
                    self.backend.as_ref(),
                    &mut self.integrations,
                    id,
                );
                self.apply_outcome(id, outcome);
                Some("key-live")
            }
            DeviceEvent::Rel(id) => {
                if let Some(live) = self.live.get_mut(id as usize) {
                    live.pressed = false;
                }
                let outcome = self.engine.on_release(
                    &mut self.state,
                    self.backend.as_ref(),
                    &mut self.integrations,
                    id,
                );
                self.apply_outcome(id, outcome);
                Some("key-live")
            }
            DeviceEvent::ReqImg { img_id, .. } => {
                self.uploaded.remove(&img_id);
                if let Err(e) = self.upload_needed(&img_id) {
                    self.push_log(e);
                }
                Some("serial-log")
            }
            DeviceEvent::CalibStart => {
                self.status.calibrating = true;
                Some("device-status")
            }
            DeviceEvent::CalibCancelled | DeviceEvent::CalibDone => {
                self.status.calibrating = false;
                let _ = self.render_deck();
                Some("device-status")
            }
            _ => None,
        }
    }

    fn apply_outcome(&mut self, id: u8, outcome: ActionOutcome) {
        if let Some(msg) = outcome.message {
            self.push_log(msg);
        }
        if let Some(live) = self.live.get_mut(id as usize) {
            if let Some(label) = outcome.label {
                live.label = Some(label);
            }
            if let Some((level, muted)) = outcome.level {
                live.level = Some(level);
                live.muted = muted;
                let _ = self.send_command(Command::Lvl {
                    id,
                    level: Some(level),
                    muted,
                });
            }
        }
        if outcome.page_changed {
            self.live = vec![LiveKey::default(); protocol::KEY_COUNT];
            let _ = self.state.save();
            let _ = self.render_deck();
        } else if self
            .state
            .config
            .key(&self.state.current_page, id as usize)
            .map(|k| k.kind == "toggle")
            .unwrap_or(false)
        {
            let _ = self.render_deck();
        }
    }

    pub fn trigger_ui_key(&mut self, id: u8) {
        self.engine.on_touch(id);
        let outcome = self.engine.on_release(
            &mut self.state,
            self.backend.as_ref(),
            &mut self.integrations,
            id,
        );
        self.apply_outcome(id, outcome);
    }

    pub fn render_deck(&mut self) -> Result<(), String> {
        if !self.status.connected || self.status.calibrating {
            return Ok(());
        }
        let page = self.state.current_page.clone();
        let keys = self.state.config.page_keys(&page);
        let fingerprint = format!("{page}:{:?}:{}", keys, self.force_resend);
        if fingerprint == self.last_render && !self.force_resend {
            return Ok(());
        }
        self.send_command(Command::Clr)?;
        let settings = self.state.config.settings();
        self.send_command(Command::Bright(settings.brightness))?;
        if settings.grid_dx != 0 || settings.grid_dy != 0 {
            self.send_command(Command::GridOff {
                dx: settings.grid_dx,
                dy: settings.grid_dy,
            })?;
        }

        let toggle_page = self.state.toggle_index();
        let mut keep_ids = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            let id = i as u8;
            match key {
                None => {
                    self.send_command(Command::Btn {
                        id,
                        color: Rgb(0, 0, 0),
                        text: String::new(),
                    })?;
                }
                Some(key) => {
                    let on = key.kind == "toggle" && self.state.toggle_on[toggle_page][i];
                    let (color, title, image) = if on {
                        (
                            key.extra_str("color_b").unwrap_or("#22c55e").to_owned(),
                            key.extra_str("title_b").unwrap_or("ON").to_owned(),
                            key.image_b_path().map(str::to_owned),
                        )
                    } else {
                        (
                            key.color.clone(),
                            live_title(self.live.get(i), key),
                            key.image_path().map(str::to_owned),
                        )
                    };
                    let encoded = self.prepare_image(encode_key_image(image.as_deref(), &key.kind, &color, &title));
                    keep_ids.push(encoded.img_id.clone());
                    self.ensure_uploaded(&encoded)?;
                    let rgb = Rgb::from_hex(&color);
                    let cmd = if encoded.gif {
                        Command::BtnGif {
                            id,
                            color: rgb,
                            img_id: encoded.img_id.clone(),
                            text: title.clone(),
                        }
                    } else {
                        Command::BtnImg {
                            id,
                            color: rgb,
                            img_id: encoded.img_id.clone(),
                            text: title.clone(),
                        }
                    };
                    self.send_command(cmd)?;
                    if key.kind == "toggle" {
                        let alt = key.toggle_b();
                        let alt_img = self.prepare_image(encode_key_image(alt.image_path(), &alt.kind, &alt.color, &alt.title));
                        keep_ids.push(alt_img.img_id.clone());
                        self.ensure_uploaded(&alt_img)?;
                        let alt_cmd = if alt_img.gif {
                            Command::BtnGif {
                                id,
                                color: Rgb::from_hex(&alt.color),
                                img_id: alt_img.img_id,
                                text: alt.title,
                            }
                        } else {
                            Command::BtnImg {
                                id,
                                color: Rgb::from_hex(&alt.color),
                                img_id: alt_img.img_id,
                                text: alt.title,
                            }
                        };
                        self.send_command(Command::Alt(Box::new(alt_cmd)))?;
                    }
                    if matches!(
                        key.kind.as_str(),
                        "sys_vol_up"
                            | "sys_vol_down"
                            | "sys_mute"
                            | "app_vol_up"
                            | "app_vol_down"
                            | "app_vol_mute"
                            | "app_vol_status"
                    ) {
                        if let Some(live) = self.live.get(i) {
                            if let Some(level) = live.level {
                                self.send_command(Command::Lvl {
                                    id,
                                    level: Some(level),
                                    muted: live.muted,
                                })?;
                            }
                        }
                    }
                }
            }
        }
        if !keep_ids.is_empty() {
            let _ = self.send_keep(&keep_ids);
        }
        self.force_resend = false;
        self.last_render = fingerprint;
        Ok(())
    }

    fn send_keep(&mut self, ids: &[String]) -> Result<(), String> {
        let mut unique: Vec<String> = ids.to_vec();
        unique.sort();
        unique.dedup();
        self.send_command(Command::KeepBegin(unique.len()))?;
        for chunk in unique.chunks(40) {
            self.send_command(Command::Keep(chunk.to_vec()))?;
        }
        self.send_command(Command::KeepEnd)
    }

    fn ensure_uploaded(&mut self, encoded: &EncodedImage) -> Result<(), String> {
        if !self.force_resend && self.uploaded.contains(&encoded.img_id) {
            return Ok(());
        }
        self.device.send(HostToDevice::Upload {
            img_id: encoded.img_id.clone(),
            bytes: encoded.bytes.clone(),
            crc32: encoded.crc32,
        })?;
        // The serial worker uploads asynchronously; mark it so a page redraw
        // does not enqueue the same payload twice before ACK arrives.
        self.uploaded.insert(encoded.img_id.clone());
        Ok(())
    }

    fn upload_needed(&mut self, img_id: &str) -> Result<(), String> {
        let page = self.state.current_page.clone();
        for key in self.state.config.page_keys(&page).into_iter().flatten() {
            for path in [key.image_path(), key.image_b_path()] {
                if let Some(path) = path {
                    if let Ok(encoded) = image::encode_path(Path::new(path)) {
                        let encoded = self.prepare_image(encoded);
                        if encoded.img_id == img_id {
                            return self.ensure_uploaded_force(&encoded);
                        }
                    }
                }
            }
            let generated = self.prepare_image(image::encode_generated(&key.kind, &key.color, &key.title));
            if generated.img_id == img_id {
                return self.ensure_uploaded_force(&generated);
            }
            let alt = key.toggle_b();
            let generated_b = self.prepare_image(image::encode_generated(&alt.kind, &alt.color, &alt.title));
            if generated_b.img_id == img_id {
                return self.ensure_uploaded_force(&generated_b);
            }
        }
        Err(format!("REQ_IMG for unknown id {img_id}"))
    }

    fn ensure_uploaded_force(&mut self, encoded: &EncodedImage) -> Result<(), String> {
        self.uploaded.remove(&encoded.img_id);
        self.ensure_uploaded(encoded)
    }

    pub fn resend_images(&mut self) -> Result<(), String> {
        self.uploaded.clear();
        self.force_resend = true;
        self.render_deck()
    }

    pub fn reload_integrations(&mut self) {
        let cfg = self.state.config.integrations();
        self.integrations.apply(&cfg);
    }

    fn prepare_image(&self, encoded: EncodedImage) -> EncodedImage {
        let caps = self.status.caps.as_deref().map(Caps::parse);
        let allow_rle = caps.as_ref().map(Caps::rle).unwrap_or(true);
        if allow_rle {
            encoded
        } else {
            image::prefer_raw(encoded)
        }
    }

    pub fn refresh_live_integrations(&mut self) {
        if self.integrations.obs.status().starts_with("connected") {
            let _ = self.integrations.obs.refresh();
        }
        let scene = self.integrations.obs.program_scene().to_owned();
        let recording = self.integrations.obs.recording();
        let streaming = self.integrations.obs.streaming();
        let muted = self.integrations.discord.muted();
        let deafened = self.integrations.discord.deafened();
        let page = self.state.current_page.clone();
        for (i, key) in self.state.config.page_keys(&page).into_iter().enumerate() {
            let Some(key) = key else { continue };
            let Some(live) = self.live.get_mut(i) else { continue };
            match key.kind.as_str() {
                "obs_scene" if !scene.is_empty() && key.value == scene => {
                    live.label = Some(scene.clone());
                }
                "obs_record" => live.label = Some(if recording { "REC".into() } else { "REC OFF".into() }),
                "obs_stream" => live.label = Some(if streaming { "LIVE".into() } else { "STREAM".into() }),
                "obs_mute" => {
                    if let Ok(is_muted) = self.integrations.obs.input_muted(&key.value) {
                        live.muted = is_muted;
                    }
                }
                "sys_discord_mute" => live.label = Some(if muted { "MUTED".into() } else { "MIC".into() }),
                "sys_discord_deaf" => live.label = Some(if deafened { "DEAF".into() } else { "HEAR".into() }),
                _ => {}
            }
        }
    }

    pub fn maybe_autoswitch(&mut self) {
        if self.last_autoswitch.elapsed() < Duration::from_millis(800) {
            return;
        }
        self.last_autoswitch = Instant::now();
        self.refresh_live_integrations();
        if !self.state.config.auto_switch_enabled() {
            return;
        }
        let Ok(Some(app)) = self.backend.active_app() else {
            return;
        };
        let app_l = app.to_ascii_lowercase();
        for (page, value) in self.state.config.auto_profiles() {
            if let Some(name) = value.as_str() {
                if !name.is_empty() && app_l.contains(&name.to_ascii_lowercase()) {
                    if self.state.current_page != page {
                        self.state.current_page = page;
                        self.state.page_stack.clear();
                        let _ = self.render_deck();
                    }
                    return;
                }
            }
        }
    }
}

fn live_title(live: Option<&LiveKey>, key: &KeyConfig) -> String {
    live.and_then(|l| l.label.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| key.title.clone())
}

fn encode_key_image(path: Option<&str>, kind: &str, color: &str, title: &str) -> EncodedImage {
    if let Some(path) = path {
        if let Ok(encoded) = image::encode_path(Path::new(path)) {
            return encoded;
        }
    }
    image::encode_generated(kind, color, title)
}

fn sanitize_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("upload.bin");
    base.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn spawn_event_loop(app: AppHandle, host: SharedHost, rx: Receiver<DeviceToHost>) {
    thread::Builder::new()
        .name("wdeck-events".into())
        .spawn(move || {
            loop {
                match rx.recv_timeout(Duration::from_millis(800)) {
                    Ok(msg) => {
                        let event_name = {
                            let mut guard = match host.lock() {
                                Ok(g) => g,
                                Err(_) => break,
                            };
                            let name = guard.handle_device(msg);
                            guard.maybe_autoswitch();
                            let snap = guard.snapshot();
                            (name, snap)
                        };
                        if let Some(name) = event_name.0 {
                            let _ = app.emit(name, &event_name.1);
                        }
                        let _ = app.emit("host-snapshot", &event_name.1);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Ok(mut guard) = host.lock() {
                            guard.maybe_autoswitch();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("event loop");
}
