//! macOS implementation of [`PlatformBackend`].
//!
//! Hotkeys use `CGEvent` and need Accessibility permission. Volume uses
//! AppleScript. Launching uses `open`. Per-app mixer is a clean fallback.

use std::process::Command;

use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGKeyCode};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

use super::{
    LaunchSpec, MediaKey, PlatformBackend, PlatformError, PlatformResult, VolumeStatus, unavailable,
};

#[derive(Debug, Default)]
pub struct MacOsBackend;

impl MacOsBackend {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for MacOsBackend {
    fn name(&self) -> &'static str {
        "macOS"
    }

    fn active_app(&self) -> PlatformResult<Option<String>> {
        let out = Command::new("osascript")
            .args([
                "-e",
                "tell application \"System Events\" to get name of first application process whose frontmost is true",
            ])
            .output()
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((!name.is_empty()).then_some(name))
    }

    fn send_hotkey(&self, hotkey: &str) -> PlatformResult<()> {
        post_hotkey(hotkey)
    }

    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()> {
        if spec.focus_if_running && !spec.target.is_empty() {
            let script = format!(
                "tell application \"{}\" to activate",
                spec.target.replace('"', "")
            );
            let _ = Command::new("osascript").args(["-e", &script]).status();
        }
        let mut cmd = Command::new("open");
        if spec.target.ends_with(".app") || !spec.target.contains('/') {
            cmd.args(["-a", &spec.target]);
        } else {
            cmd.arg(&spec.target);
        }
        if !spec.args.trim().is_empty() {
            cmd.arg("--args");
            cmd.args(super::split_args(&spec.args));
        }
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(format!("open failed: {e}")))
    }

    fn open_url(&self, url: &str) -> PlatformResult<()> {
        Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn system_volume(&self) -> PlatformResult<VolumeStatus> {
        let out = Command::new("osascript")
            .args(["-e", "output volume of (get volume settings)"])
            .output()
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        let level = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0);
        let mute_out = Command::new("osascript")
            .args(["-e", "output muted of (get volume settings)"])
            .output()
            .ok();
        let muted = mute_out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
            .unwrap_or(false);
        Ok(VolumeStatus { level, muted })
    }

    fn set_system_volume(&self, volume: f32) -> PlatformResult<()> {
        let pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
        Command::new("osascript")
            .args(["-e", &format!("set volume output volume {pct}")])
            .status()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus> {
        let current = self.system_volume()?;
        let muted = !current.muted;
        Command::new("osascript")
            .args(["-e", &format!("set volume output muted {muted}")])
            .status()
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        self.system_volume()
    }

    fn cycle_audio_output(&self) -> PlatformResult<String> {
        Err(unavailable(
            "cycle_audio_output",
            "pick the output in System Settings › Sound",
        ))
    }

    fn media_key(&self, key: MediaKey) -> PlatformResult<()> {
        // NX media keys need IOKit HID posting; fall back to the common Music/Spotify shortcuts.
        match key {
            MediaKey::PlayPause => self.send_hotkey("space"),
            MediaKey::Next => self.send_hotkey("cmd+right"),
            MediaKey::Previous => self.send_hotkey("cmd+left"),
        }
    }

    fn sleep_system(&self) -> PlatformResult<()> {
        Command::new("pmset")
            .arg("sleepnow")
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn shutdown_system(&self) -> PlatformResult<()> {
        Command::new("osascript")
            .args(["-e", "tell application \"System Events\" to shut down"])
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn app_volume(&self, _process: &str) -> PlatformResult<VolumeStatus> {
        Err(unavailable(
            "app_volume",
            "macOS has no public per-app mixer API; system volume still works",
        ))
    }

    fn nudge_app_volume(&self, process: &str, _delta: i8) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }

    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }
}

fn post_hotkey(hotkey: &str) -> PlatformResult<()> {
    let parts: Vec<&str> = hotkey.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Err(PlatformError::Other("empty hotkey".into()));
    }
    let mut flags = CGEventFlags::CGEventFlagNull;
    for part in &parts[..parts.len() - 1] {
        flags |= match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "meta" | "win" | "super" => CGEventFlags::CGEventFlagCommand,
            "ctrl" | "control" => CGEventFlags::CGEventFlagControl,
            "alt" | "option" | "opt" => CGEventFlags::CGEventFlagAlternate,
            "shift" => CGEventFlags::CGEventFlagShift,
            _ => CGEventFlags::CGEventFlagNull,
        };
    }
    let key = mac_keycode(parts[parts.len() - 1])
        .ok_or_else(|| PlatformError::Other(format!("unknown key in {hotkey}")))?;
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| PlatformError::Other("CGEventSource failed (Accessibility permission?)".into()))?;
    let down = CGEvent::new_keyboard_event(source.clone(), key, true)
        .map_err(|_| PlatformError::Other("CGEvent key down failed".into()))?;
    down.set_flags(flags);
    down.post(CGEventTapLocation::HID);
    let up = CGEvent::new_keyboard_event(source, key, false)
        .map_err(|_| PlatformError::Other("CGEvent key up failed".into()))?;
    up.set_flags(flags);
    up.post(CGEventTapLocation::HID);
    Ok(())
}

fn mac_keycode(name: &str) -> Option<CGKeyCode> {
    let n = name.to_ascii_lowercase();
    Some(match n.as_str() {
        "a" => 0x00,
        "s" => 0x01,
        "d" => 0x02,
        "f" => 0x03,
        "h" => 0x04,
        "g" => 0x05,
        "z" => 0x06,
        "x" => 0x07,
        "c" => 0x08,
        "v" => 0x09,
        "b" => 0x0B,
        "q" => 0x0C,
        "w" => 0x0D,
        "e" => 0x0E,
        "r" => 0x0F,
        "y" => 0x10,
        "t" => 0x11,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "6" => 0x16,
        "5" => 0x17,
        "equal" | "=" => 0x18,
        "9" => 0x19,
        "7" => 0x1A,
        "minus" | "-" => 0x1B,
        "8" => 0x1C,
        "0" => 0x1D,
        "o" => 0x1F,
        "u" => 0x20,
        "i" => 0x22,
        "p" => 0x23,
        "return" | "enter" => 0x24,
        "l" => 0x25,
        "j" => 0x26,
        "k" => 0x28,
        "n" => 0x2D,
        "m" => 0x2E,
        "tab" => 0x30,
        "space" => 0x31,
        "delete" | "backspace" => 0x33,
        "escape" | "esc" => 0x35,
        "left" => 0x7B,
        "right" => 0x7C,
        "down" => 0x7D,
        "up" => 0x7E,
        "f1" => 0x7A,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6D,
        "f11" => 0x67,
        "f12" => 0x6F,
        _ => return None,
    })
}
