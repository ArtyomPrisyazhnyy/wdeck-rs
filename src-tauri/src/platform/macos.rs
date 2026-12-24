//! macOS implementation of [`PlatformBackend`] (stub).
//!
//! Planned: active app via `NSWorkspace.frontmostApplication`, hotkeys via
//! `CGEvent` (needs Accessibility permission), launching via `open`/`NSWorkspace`,
//! volume via CoreAudio default output device.

use super::{PlatformBackend, PlatformResult, not_implemented};

#[derive(Debug, Default)]
pub struct MacOsBackend;

impl PlatformBackend for MacOsBackend {
    fn name(&self) -> &'static str {
        "macOS"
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
