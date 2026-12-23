//! Windows implementation of [`PlatformBackend`] (stub).
//!
//! Planned: active window via Win32 `GetForegroundWindow`, hotkeys via
//! `SendInput`, launching via `ShellExecuteW`, volume via Core Audio
//! (`IAudioEndpointVolume`).

use super::{PlatformBackend, PlatformResult, not_implemented};

#[derive(Debug, Default)]
pub struct WindowsBackend;

impl PlatformBackend for WindowsBackend {
    fn name(&self) -> &'static str {
        "Windows"
    }

    fn active_app(&self) -> PlatformResult<Option<String>> {
        Err(not_implemented("active_app"))
    }

    fn send_hotkey(&self, _hotkey: &str) -> PlatformResult<()> {
        Err(not_implemented("send_hotkey"))
    }

    fn launch_app(&self, _target: &str) -> PlatformResult<()> {
        Err(not_implemented("launch_app"))
    }

    fn set_system_volume(&self, _volume: f32) -> PlatformResult<()> {
        Err(not_implemented("set_system_volume"))
    }
}
