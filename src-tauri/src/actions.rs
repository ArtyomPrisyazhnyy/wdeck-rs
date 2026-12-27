//! Key action engine: folders, multi-action, toggle, long press, OS actions,
//! integrations and custom scripts.

use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::integrations::Integrations;
use crate::platform::{LaunchSpec, MediaKey, PlatformBackend};
use crate::state::{AppState, KeyConfig, MAIN_PAGE};

const SHUTDOWN_ARM: Duration = Duration::from_secs(3);
const LONG_PRESS_MS: u128 = 400;

#[derive(Clone, Debug, Default)]
pub struct ActionOutcome {
    pub page_changed: bool,
    pub label: Option<String>,
    pub level: Option<(u8, bool)>,
    pub message: Option<String>,
}

pub struct ActionEngine {
    pub press_started: Option<(u8, Instant)>,
    pub long_fired: bool,
    pub last_hold_volume: Instant,
}

impl Default for ActionEngine {
    fn default() -> Self {
        Self {
            press_started: None,
            long_fired: false,
            last_hold_volume: Instant::now() - Duration::from_secs(1),
        }
    }
}

impl ActionEngine {
    pub fn on_touch(&mut self, id: u8) {
        self.press_started = Some((id, Instant::now()));
        self.long_fired = false;
    }

    pub fn on_hold(
        &mut self,
        state: &mut AppState,
        backend: &dyn PlatformBackend,
        integrations: &mut Integrations,
        id: u8,
    ) -> ActionOutcome {
        let Some(key) = state.config.key(&state.current_page, id as usize) else {
            return ActionOutcome::default();
        };
        if is_repeatable(&key.kind) {
            if self.last_hold_volume.elapsed() >= Duration::from_millis(120) {
                self.last_hold_volume = Instant::now();
                return execute_key(state, backend, integrations, id, &key, false);
            }
            return ActionOutcome::default();
        }
        if let Some(long) = key.long_press() {
            let held = self
                .press_started
                .filter(|(k, _)| *k == id)
                .map(|(_, t)| t.elapsed().as_millis() >= LONG_PRESS_MS)
                .unwrap_or(true);
            if held && !self.long_fired {
                self.long_fired = true;
                return execute_key(state, backend, integrations, id, &long, false);
            }
        }
        ActionOutcome::default()
    }

    pub fn on_release(
        &mut self,
        state: &mut AppState,
        backend: &dyn PlatformBackend,
        integrations: &mut Integrations,
        id: u8,
    ) -> ActionOutcome {
        let long = self.long_fired;
        self.press_started = None;
        self.long_fired = false;
        if long {
            return ActionOutcome::default();
        }
        let Some(key) = state.config.key(&state.current_page, id as usize) else {
            return ActionOutcome::default();
        };
        execute_key(state, backend, integrations, id, &key, false)
    }
}

fn is_repeatable(kind: &str) -> bool {
    matches!(
        kind,
        "sys_vol_up" | "sys_vol_down" | "app_vol_up" | "app_vol_down" | "ha_temp_up" | "ha_temp_down"
    )
}

pub fn execute_key(
    state: &mut AppState,
    backend: &dyn PlatformBackend,
    integrations: &mut Integrations,
    id: u8,
    key: &KeyConfig,
    nested: bool,
) -> ActionOutcome {
    match key.kind.as_str() {
        "folder" => open_folder(state, key),
        "back" => go_back(state),
        "multi" => run_multi(state, backend, integrations, id, key),
        "toggle" => run_toggle(state, backend, integrations, id, key),
        "hotkey" => result_msg(backend.send_hotkey(&key.value)),
        "open" => result_msg(backend.launch_app(&LaunchSpec {
            target: key.value.clone(),
            args: key.extra_str("args").unwrap_or("").to_owned(),
            cwd: key.extra_str("cwd").unwrap_or("").to_owned(),
            focus_if_running: key.extra_bool("focus") || !key.extra.contains_key("focus"),
        })),
        "url" => run_url(backend, key),
        "sys_vol_up" => volume_nudge(backend, step_of(key, 5)),
        "sys_vol_down" => volume_nudge(backend, -step_of(key, 5)),
        "sys_mute" => match backend.toggle_system_mute() {
            Ok(v) => ActionOutcome {
                level: Some((v.level, v.muted)),
                label: Some(if v.muted { "MUTED".into() } else { "MUTE".into() }),
                ..ActionOutcome::default()
            },
            Err(e) => fail(e),
        },
        "sys_audio_switch" => match backend.cycle_audio_output() {
            Ok(name) => ActionOutcome {
                message: Some(name),
                ..ActionOutcome::default()
            },
            Err(e) => fail(e),
        },
        "sys_sleep" => result_msg(backend.sleep_system()),
        "sys_shutdown" => shutdown_guard(backend, nested),
        "spot_prev" => result_msg(backend.media_key(MediaKey::Previous)),
        "spot_play" => result_msg(backend.media_key(MediaKey::PlayPause)),
        "spot_next" => result_msg(backend.media_key(MediaKey::Next)),
        "app_vol_up" => app_nudge(backend, &key.value, step_of(key, 5)),
        "app_vol_down" => app_nudge(backend, &key.value, -step_of(key, 5)),
        "app_vol_mute" | "app_vol_status" => match backend.toggle_app_mute(&key.value) {
            Ok(v) => ActionOutcome {
                level: Some((v.level, v.muted)),
                ..ActionOutcome::default()
            },
            Err(e) => fail(e),
        },
        "obs_scene" => match integrations.obs.set_scene(&key.value) {
            Ok(()) => ActionOutcome {
                label: Some(key.value.clone()),
                ..ActionOutcome::default()
            },
            Err(e) => fail_str(e),
        },
        "obs_record" => match integrations.obs.toggle_record() {
            Ok(on) => ActionOutcome {
                label: Some(if on { "REC".into() } else { "REC OFF".into() }),
                ..ActionOutcome::default()
            },
            Err(e) => fail_str(e),
        },
        "obs_stream" => match integrations.obs.toggle_stream() {
            Ok(on) => ActionOutcome {
                label: Some(if on { "LIVE".into() } else { "STREAM".into() }),
                ..ActionOutcome::default()
            },
            Err(e) => fail_str(e),
        },
        "obs_mute" => match integrations.obs.toggle_mute(&key.value) {
            Ok(muted) => ActionOutcome {
                label: Some(if muted { "MUTED".into() } else { key.value.clone() }),
                ..ActionOutcome::default()
            },
            Err(e) => fail_str(e),
        },
        "ha_toggle" => match integrations.ha.toggle(&key.value) {
            Ok(v) => ha_label(v),
            Err(e) => fail_str(e),
        },
        "ha_state" => match integrations.ha.state(&key.value) {
            Ok(v) => ha_label(v),
            Err(e) => fail_str(e),
        },
        "ha_temp_up" => match integrations.ha.nudge_temp(&key.value, step_f(key, 0.5)) {
            Ok(v) => ha_label(v),
            Err(e) => fail_str(e),
        },
        "ha_temp_down" => match integrations.ha.nudge_temp(&key.value, -step_f(key, 0.5)) {
            Ok(v) => ha_label(v),
            Err(e) => fail_str(e),
        },
        "sys_discord_mute" => discord_or_hotkey(backend, integrations, true),
        "sys_discord_deaf" => discord_or_hotkey(backend, integrations, false),
        "sys_discord_voice" => ActionOutcome {
            label: Some(integrations.discord.voice_label()),
            ..ActionOutcome::default()
        },
        "sys_discord_leave" => match integrations.discord.leave() {
            Ok(()) => ActionOutcome::default(),
            Err(_) => result_msg(backend.send_hotkey(discord_leave_hotkey(backend.name()))),
        },
        "script" | "plugin" => run_script(state, key),
        other if other.starts_with("plugin:") || other.starts_with("script:") => run_script(state, key),
        _ => ActionOutcome {
            message: Some(format!("unknown action {}", key.kind)),
            ..ActionOutcome::default()
        },
    }
}

fn open_folder(state: &mut AppState, key: &KeyConfig) -> ActionOutcome {
    let page = key.folder_page();
    let _ = state.config.ensure_folder_back(&page);
    state.page_stack.push(state.current_page.clone());
    state.current_page = page;
    state.selected_key = None;
    ActionOutcome {
        page_changed: true,
        ..ActionOutcome::default()
    }
}

fn go_back(state: &mut AppState) -> ActionOutcome {
    state.current_page = state
        .page_stack
        .pop()
        .unwrap_or_else(|| MAIN_PAGE.to_owned());
    state.selected_key = None;
    ActionOutcome {
        page_changed: true,
        ..ActionOutcome::default()
    }
}

fn run_multi(
    state: &mut AppState,
    backend: &dyn PlatformBackend,
    integrations: &mut Integrations,
    id: u8,
    key: &KeyConfig,
) -> ActionOutcome {
    let mut last = ActionOutcome::default();
    for step in key.steps() {
        if step.delay_ms > 0 {
            thread::sleep(Duration::from_millis(step.delay_ms.min(10_000)));
        }
        last = execute_key(state, backend, integrations, id, &step.as_key(), true);
    }
    last
}

fn run_toggle(
    state: &mut AppState,
    backend: &dyn PlatformBackend,
    integrations: &mut Integrations,
    id: u8,
    key: &KeyConfig,
) -> ActionOutcome {
    let page_i = state.toggle_index();
    let on = state.toggle_on[page_i][id as usize];
    let outcome = if on {
        execute_key(state, backend, integrations, id, &key.toggle_b(), true)
    } else {
        let primary = KeyConfig {
            kind: key
                .extra_str("type_a")
                .unwrap_or("hotkey")
                .to_owned(),
            color: key.color.clone(),
            title: key.title.clone(),
            value: key.value.clone(),
            extra: key.extra.clone(),
        };
        if primary.kind == "toggle" {
            result_msg(backend.send_hotkey(&key.value))
        } else {
            execute_key(state, backend, integrations, id, &primary, true)
        }
    };
    state.toggle_on[page_i][id as usize] = !on;
    outcome
}

fn run_url(backend: &dyn PlatformBackend, key: &KeyConfig) -> ActionOutcome {
    let method = key.extra_str("method").unwrap_or("").to_uppercase();
    if method.is_empty() || method == "OPEN" {
        return result_msg(backend.open_url(&key.value));
    }
    let mut req = match method.as_str() {
        "POST" => ureq::post(&key.value),
        "PUT" => ureq::put(&key.value),
        "PATCH" => ureq::request("PATCH", &key.value),
        "DELETE" => ureq::delete(&key.value),
        _ => ureq::get(&key.value),
    };
    if let Some(headers) = key.extra.get("headers").and_then(Value::as_object) {
        for (k, v) in headers {
            if let Some(val) = v.as_str() {
                req = req.set(k, val);
            }
        }
    }
    let body = key.extra_str("body").unwrap_or("");
    let sent = if body.is_empty() {
        req.call()
    } else {
        req.set("Content-Type", "application/json").send_string(body)
    };
    match sent {
        Ok(resp) => ActionOutcome {
            message: Some(format!("HTTP {}", resp.status())),
            label: Some(resp.status().to_string()),
            ..ActionOutcome::default()
        },
        Err(e) => fail_str(e.to_string()),
    }
}

fn volume_nudge(backend: &dyn PlatformBackend, delta: i8) -> ActionOutcome {
    match backend.nudge_system_volume(delta) {
        Ok(v) => ActionOutcome {
            level: Some((v.level, v.muted)),
            ..ActionOutcome::default()
        },
        Err(e) => fail(e),
    }
}

fn app_nudge(backend: &dyn PlatformBackend, process: &str, delta: i8) -> ActionOutcome {
    match backend.nudge_app_volume(process, delta) {
        Ok(v) => ActionOutcome {
            level: Some((v.level, v.muted)),
            ..ActionOutcome::default()
        },
        Err(e) => fail(e),
    }
}

fn shutdown_guard(backend: &dyn PlatformBackend, nested: bool) -> ActionOutcome {
    // Nested multi-action still requires the safety tap; the engine stores the arm on the host.
    let _ = nested;
    ActionOutcome {
        message: Some("shutdown-arm".into()),
        label: Some("CONFIRM".into()),
        ..ActionOutcome::default()
    }
    .tap_shutdown(backend)
}

trait ShutdownTap {
    fn tap_shutdown(self, backend: &dyn PlatformBackend) -> ActionOutcome;
}

// The real arming lives on ActionEngine via host; keep a process-wide arm for nested calls.
static SHUTDOWN_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

impl ShutdownTap for ActionOutcome {
    fn tap_shutdown(self, backend: &dyn PlatformBackend) -> ActionOutcome {
        let mut armed = SHUTDOWN_AT.lock().unwrap();
        if armed
            .map(|t| t.elapsed() <= SHUTDOWN_ARM)
            .unwrap_or(false)
        {
            *armed = None;
            return result_msg(backend.shutdown_system());
        }
        *armed = Some(Instant::now());
        ActionOutcome {
            message: Some("Tap again within 3s to shut down".into()),
            label: Some("CONFIRM".into()),
            ..ActionOutcome::default()
        }
    }
}

fn discord_or_hotkey(
    backend: &dyn PlatformBackend,
    integrations: &mut Integrations,
    mute: bool,
) -> ActionOutcome {
    let result = if mute {
        integrations.discord.toggle_mute()
    } else {
        integrations.discord.toggle_deafen()
    };
    match result {
        Ok(on) => ActionOutcome {
            label: Some(if on { "ON".into() } else { "OFF".into() }),
            ..ActionOutcome::default()
        },
        Err(_) => {
            let hotkey = if mute {
                discord_mute_hotkey(backend.name())
            } else {
                discord_deaf_hotkey(backend.name())
            };
            result_msg(backend.send_hotkey(hotkey))
        }
    }
}

fn discord_mute_hotkey(platform: &str) -> &'static str {
    if platform == "macOS" {
        "cmd+shift+m"
    } else {
        "ctrl+shift+m"
    }
}
fn discord_deaf_hotkey(platform: &str) -> &'static str {
    if platform == "macOS" {
        "cmd+shift+d"
    } else {
        "ctrl+shift+d"
    }
}
fn discord_leave_hotkey(platform: &str) -> &'static str {
    if platform == "macOS" {
        "cmd+shift+e"
    } else {
        "ctrl+shift+e"
    }
}

fn run_script(state: &AppState, key: &KeyConfig) -> ActionOutcome {
    let path = if !key.value.is_empty() {
        key.value.clone()
    } else {
        key.extra_str("path").unwrap_or("").to_owned()
    };
    if path.is_empty() {
        return fail_str("script path is empty".into());
    }
    let args = key.extra_str("args").unwrap_or("");
    let mut cmd = if path.ends_with(".py") {
        let mut c = Command::new(python_bin());
        c.arg(&path);
        c
    } else if path.ends_with(".ps1") {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-File", &path]);
        c
    } else {
        Command::new(&path)
    };
    if !args.is_empty() {
        cmd.args(crate::platform::split_args(args));
    }
    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let label: String = stdout.lines().next().unwrap_or("").chars().take(16).collect();
            let _ = state;
            ActionOutcome {
                label: if label.is_empty() { None } else { Some(label) },
                message: Some(stdout),
                ..ActionOutcome::default()
            }
        }
        Err(e) => fail_str(e.to_string()),
    }
}

fn python_bin() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

fn step_of(key: &KeyConfig, default: i8) -> i8 {
    key.extra_u64("step").map(|n| n as i8).unwrap_or(default)
}
fn step_f(key: &KeyConfig, default: f64) -> f64 {
    key.extra_f64("step").unwrap_or(default)
}

fn ha_label(value: Value) -> ActionOutcome {
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_owned();
    ActionOutcome {
        label: Some(state),
        ..ActionOutcome::default()
    }
}

fn result_msg(result: crate::platform::PlatformResult<()>) -> ActionOutcome {
    match result {
        Ok(()) => ActionOutcome::default(),
        Err(e) => fail(e),
    }
}

fn fail(error: crate::platform::PlatformError) -> ActionOutcome {
    fail_str(error.to_string())
}

fn fail_str(message: String) -> ActionOutcome {
    ActionOutcome {
        message: Some(message),
        ..ActionOutcome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::RecordingBackend;
    use crate::state::{DeckConfig, MAIN_PAGE};
    use serde_json::{Map, json};
    use std::path::PathBuf;

    fn engine_state() -> AppState {
        let mut state = AppState::load(PathBuf::from("/tmp/wdeck-rs-action-test.json"), None, "test");
        state.config = DeckConfig::defaults();
        state
    }

    fn key(kind: &str, value: &str) -> KeyConfig {
        KeyConfig {
            kind: kind.into(),
            color: "#ffffff".into(),
            title: kind.into(),
            value: value.into(),
            extra: Map::new(),
        }
    }

    #[test]
    fn folder_and_back() {
        let mut state = engine_state();
        let backend = RecordingBackend::default();
        let mut integrations = Integrations::new();
        let mut folder = key("folder", "folder_apps");
        folder.title = "APPS".into();
        state.config.set_key(MAIN_PAGE, 0, Some(folder)).unwrap();
        let mut engine = ActionEngine::default();
        engine.on_touch(0);
        let out = engine.on_release(&mut state, &backend, &mut integrations, 0);
        assert!(out.page_changed);
        assert_eq!(state.current_page, "folder_apps");
        assert_eq!(state.config.key("folder_apps", 14).unwrap().kind, "back");
        engine.on_touch(14);
        let out = engine.on_release(&mut state, &backend, &mut integrations, 14);
        assert!(out.page_changed);
        assert_eq!(state.current_page, MAIN_PAGE);
    }

    #[test]
    fn multi_action_runs_in_order() {
        let mut state = engine_state();
        let backend = RecordingBackend::default();
        let mut integrations = Integrations::new();
        let mut multi = key("multi", "");
        multi.extra.insert(
            "steps".into(),
            json!([
                { "type": "hotkey", "value": "ctrl+a", "delay_ms": 0 },
                { "type": "hotkey", "value": "ctrl+c", "delay_ms": 0 }
            ]),
        );
        execute_key(&mut state, &backend, &mut integrations, 0, &multi, false);
        assert_eq!(
            backend.recorded(),
            vec!["hotkey:ctrl+a".to_string(), "hotkey:ctrl+c".to_string()]
        );
    }

    #[test]
    fn toggle_flips_between_states() {
        let mut state = engine_state();
        let backend = RecordingBackend::default();
        let mut integrations = Integrations::new();
        let mut toggle = key("toggle", "ctrl+1");
        toggle.extra.insert("type_a".into(), json!("hotkey"));
        toggle.extra.insert("type_b".into(), json!("hotkey"));
        toggle.extra.insert("value_b".into(), json!("ctrl+2"));
        state.config.set_key(MAIN_PAGE, 1, Some(toggle)).unwrap();
        let mut engine = ActionEngine::default();
        engine.on_touch(1);
        engine.on_release(&mut state, &backend, &mut integrations, 1);
        engine.on_touch(1);
        engine.on_release(&mut state, &backend, &mut integrations, 1);
        assert_eq!(
            backend.recorded(),
            vec!["hotkey:ctrl+1".to_string(), "hotkey:ctrl+2".to_string()]
        );
    }

    #[test]
    fn toggle_b_defaults_to_hotkey() {
        let mut toggle = key("toggle", "ctrl+1");
        toggle.extra.insert("value_b".into(), json!("ctrl+2"));
        let b = toggle.toggle_b();
        assert_eq!(b.kind, "hotkey");
        assert_eq!(b.value, "ctrl+2");
    }

    #[test]
    fn shutdown_needs_second_tap() {
        let backend = RecordingBackend::default();
        let first = shutdown_guard(&backend, false);
        assert_eq!(first.label.as_deref(), Some("CONFIRM"));
        assert!(backend.recorded().is_empty());
        let second = shutdown_guard(&backend, false);
        assert!(second.label.is_none());
        assert_eq!(backend.recorded(), vec!["shutdown".to_string()]);
    }
}
