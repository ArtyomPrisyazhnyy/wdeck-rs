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
use crate::platform::{self, NowPlaying, PlatformBackend};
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
    pub artwork: Option<String>,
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
    now_playing_art: Option<EncodedImage>,
    now_playing_stamp: String,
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
            now_playing_art: None,
            now_playing_stamp: String::new(),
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
        let mut settings = self.state.config.settings();
        settings.transport = "usb".into();
        settings.manual_port = port.clone();
        self.state.config.set_settings(&settings);
        self.state.save().map_err(|e| e.to_string())?;
        self.uploaded.clear();
        self.force_resend = true;
        self.device.send(HostToDevice::Connect {
            port,
            baud: settings.baud,
            cancel_calib: settings.cancel_calib,
        })
    }

    pub fn connect_wifi(&mut self, host: String, port: u16) -> Result<(), String> {
        let mut settings = self.state.config.settings();
        settings.transport = "wifi".into();
        settings.wifi_host = host.clone();
        settings.wifi_port = port;
        self.state.config.set_settings(&settings);
        self.state.save().map_err(|e| e.to_string())?;
        self.uploaded.clear();
        self.force_resend = true;
        self.device.send(HostToDevice::ConnectTcp {
            host,
            port,
            cancel_calib: settings.cancel_calib,
        })
    }

    pub fn wifi_query(&mut self, line: &str, timeout_ms: u64) -> Result<String, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.device.send(HostToDevice::Query {
            line: line.to_owned(),
            timeout_ms,
            reply: tx,
        })?;
        rx.recv_timeout(Duration::from_millis(timeout_ms + 500))
            .map_err(|_| format!("timed out waiting for {line}"))?
    }

    fn require_usb_for_wifi_setup(&self, action: &str) -> Result<(), String> {
        if !self.status.connected {
            return Err(format!(
                "Connect the deck over USB Serial before you {action}"
            ));
        }
        if self.status.transport != "usb" {
            return Err(format!(
                "Disconnect Wi-Fi and connect over USB Serial before you {action}"
            ));
        }
        Ok(())
    }

    pub fn wifi_status(&mut self) -> Result<String, String> {
        if !self.status.connected {
            return Err("Connect the deck over USB Serial or Wi-Fi before reading Wi-Fi status".into());
        }
        self.wifi_query("WIFI_STATUS", 2500)
    }

    pub fn wifi_set(&mut self, ssid: &str, password: &str) -> Result<String, String> {
        if ssid.trim().is_empty() {
            return Err("Wi-Fi SSID is empty".into());
        }
        self.require_usb_for_wifi_setup("save Wi-Fi credentials")?;
        let line = protocol::Command::WifiSet {
            ssid: ssid.trim().to_owned(),
            password: password.to_owned(),
        }
        .encode();
        let reply = self.wifi_query(&line, 18_000)?;
        if let Some(rest) = reply.strip_prefix("WIFI_OK:") {
            protocol::parse_wifi_ok(rest)?;
        } else if let Some(reason) = reply.strip_prefix("WIFI_ERR:") {
            return Err(format!("Wi-Fi provisioning failed: {reason}"));
        }
        Ok(reply)
    }

    pub fn wifi_clear(&mut self) -> Result<String, String> {
        self.require_usb_for_wifi_setup("clear Wi-Fi credentials")?;
        self.wifi_query("WIFI_CLEAR", 2500)
    }

    pub fn disconnect(&mut self) -> Result<(), String> {
        self.device.send(HostToDevice::Disconnect)
    }

    pub fn auto_connect(&mut self) -> Result<Option<String>, String> {
        let settings = self.state.config.settings();
        if !settings.auto_connect {
            return Ok(None);
        }
        if settings.transport == "wifi" && !settings.wifi_host.is_empty() {
            let host = settings.wifi_host.clone();
            let port = settings.wifi_port;
            self.connect_wifi(host.clone(), port)?;
            return Ok(Some(format!("{host}:{port}")));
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
        let fingerprint = self.deck_fingerprint();
        if fingerprint == self.last_render && !self.force_resend {
            return Ok(());
        }
        let page = self.state.current_page.clone();
        let keys = self.state.config.page_keys(&page);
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
                    let encoded = self.prepare_image(self.encode_key_art(
                        image.as_deref(),
                        &key.kind,
                        &color,
                        &title,
                    ));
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
            if key.kind == "spot_play" {
                if let Some(art) = self.now_playing_art.clone() {
                    let art = self.prepare_image(art);
                    if art.img_id == img_id {
                        return self.ensure_uploaded_force(&art);
                    }
                }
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

    pub fn maybe_autoswitch(&mut self) -> bool {
        if self.last_autoswitch.elapsed() < Duration::from_millis(800) {
            return false;
        }
        self.last_autoswitch = Instant::now();
        self.refresh_live_integrations();
        let art_changed = self.refresh_now_playing();
        if !self.state.config.auto_switch_enabled() {
            return art_changed;
        }
        let Ok(Some(app)) = self.backend.active_app() else {
            return art_changed;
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
                    return true;
                }
            }
        }
        art_changed
    }

    fn encode_key_art(&self, path: Option<&str>, kind: &str, color: &str, title: &str) -> EncodedImage {
        if kind == "spot_play" {
            if let Some(art) = &self.now_playing_art {
                return art.clone();
            }
        }
        encode_key_image(path, kind, color, title)
    }

    fn refresh_now_playing(&mut self) -> bool {
        let page_has_play = self
            .state
            .config
            .page_keys(&self.state.current_page)
            .into_iter()
            .flatten()
            .any(|key| key.kind == "spot_play");
        if !page_has_play {
            if self.now_playing_art.is_none() && self.now_playing_stamp.is_empty() {
                return false;
            }
            self.now_playing_art = None;
            self.now_playing_stamp.clear();
            self.clear_play_live();
            return true;
        }
        let info = self.backend.now_playing();
        let stamp = now_playing_stamp(info.as_ref());
        if stamp == self.now_playing_stamp {
            return false;
        }
        self.now_playing_stamp = stamp;
        self.now_playing_art = info.as_ref().and_then(|now| {
            if now.artwork.is_empty() {
                None
            } else {
                image::encode_artwork(&now.artwork).ok()
            }
        });
        self.apply_play_live(info.as_ref());
        // Play/pause and track changes must not CLR the deck or re-upload every icon.
        let _ = self.refresh_play_keys();
        true
    }

    fn deck_fingerprint(&self) -> String {
        let page = &self.state.current_page;
        let keys = self.state.config.page_keys(page);
        format!(
            "{page}:{:?}:{}:{}",
            keys, self.force_resend, self.now_playing_stamp
        )
    }

    fn refresh_play_keys(&mut self) -> Result<(), String> {
        if !self.status.connected || self.status.calibrating {
            return Ok(());
        }
        let page = self.state.current_page.clone();
        let keys = self.state.config.page_keys(&page);
        for (i, key) in keys.iter().enumerate() {
            let Some(key) = key else { continue };
            if key.kind != "spot_play" {
                continue;
            }
            let id = i as u8;
            let title = live_title(self.live.get(i), key);
            let encoded = self.prepare_image(self.encode_key_art(
                key.image_path(),
                &key.kind,
                &key.color,
                &title,
            ));
            self.ensure_uploaded(&encoded)?;
            let rgb = Rgb::from_hex(&key.color);
            let cmd = if encoded.gif {
                Command::BtnGif {
                    id,
                    color: rgb,
                    img_id: encoded.img_id,
                    text: title,
                }
            } else {
                Command::BtnImg {
                    id,
                    color: rgb,
                    img_id: encoded.img_id,
                    text: title,
                }
            };
            self.send_command(cmd)?;
        }
        self.last_render = self.deck_fingerprint();
        Ok(())
    }

    fn apply_play_live(&mut self, info: Option<&NowPlaying>) {
        let page = self.state.current_page.clone();
        for (i, key) in self.state.config.page_keys(&page).into_iter().enumerate() {
            let Some(key) = key else { continue };
            if key.kind != "spot_play" {
                continue;
            }
            let Some(live) = self.live.get_mut(i) else { continue };
            match info {
                Some(now) if !now.artwork.is_empty() || !now.title.is_empty() => {
                    live.artwork = artwork_data_url(&now.artwork);
                    if !now.title.is_empty() {
                        live.label = Some(now.title.clone());
                    }
                }
                _ => {
                    live.artwork = None;
                    live.label = None;
                }
            }
        }
    }

    fn clear_play_live(&mut self) {
        for live in &mut self.live {
            live.artwork = None;
        }
    }
}

fn live_title(live: Option<&LiveKey>, key: &KeyConfig) -> String {
    live.and_then(|l| l.label.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| key.title.clone())
}

fn now_playing_stamp(info: Option<&NowPlaying>) -> String {
    match info {
        Some(now) => format!(
            "{}|{}|{}",
            now.title,
            now.artist,
            image::image_id_for(&now.artwork, false)
        ),
        None => String::new(),
    }
}

fn artwork_data_url(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
    ))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_pause_does_not_change_now_playing_stamp() {
        let mut now = NowPlaying {
            title: "Track".into(),
            artist: "Artist".into(),
            artwork: vec![1, 2, 3, 4],
            playing: true,
        };
        let playing = now_playing_stamp(Some(&now));
        now.playing = false;
        assert_eq!(playing, now_playing_stamp(Some(&now)));
    }

    #[test]
    fn track_change_updates_now_playing_stamp() {
        let first = NowPlaying {
            title: "One".into(),
            artist: "Artist".into(),
            artwork: vec![1, 2, 3],
            playing: true,
        };
        let second = NowPlaying {
            title: "Two".into(),
            artist: "Artist".into(),
            artwork: vec![9, 8, 7],
            playing: true,
        };
        assert_ne!(
            now_playing_stamp(Some(&first)),
            now_playing_stamp(Some(&second))
        );
    }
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
                            let _ = guard.maybe_autoswitch();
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
                            if guard.maybe_autoswitch() {
                                let snap = guard.snapshot();
                                drop(guard);
                                let _ = app.emit("host-snapshot", &snap);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("event loop");
}
