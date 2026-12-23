//! OS integration (active app, hotkeys, launching apps, system volume).
#![allow(dead_code)] // skeleton: wired up to the transport/UI in later steps
//!
//! Each OS implements [`PlatformBackend`]; the UI and action engine only see
//! the trait, so Windows- and macOS-specific code stays isolated here.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("{feature} is not implemented on {platform} yet")]
    NotImplemented {
        feature: &'static str,
        platform: &'static str,
    },
    #[error("platform error: {0}")]
    Other(String),
}

pub type PlatformResult<T> = Result<T, PlatformError>;

/// OS services used by key actions.
pub trait PlatformBackend: Send + Sync {
    /// Human-readable backend name (shown in the inspector).
    fn name(&self) -> &'static str;

    /// Identifier of the currently focused application (exe name / bundle id),
    /// used for per-app page switching.
    fn active_app(&self) -> PlatformResult<Option<String>>;

    /// Sends a global keyboard shortcut, e.g. `"ctrl+shift+m"`.
    fn send_hotkey(&self, hotkey: &str) -> PlatformResult<()>;

    /// Launches an application or opens a file/URL with the default handler.
    fn launch_app(&self, target: &str) -> PlatformResult<()>;

    /// Sets the system output volume, `0.0..=1.0`.
    fn set_system_volume(&self, volume: f32) -> PlatformResult<()>;
}

/// Fallback backend for platforms without a native implementation.
pub struct UnsupportedBackend;

impl PlatformBackend for UnsupportedBackend {
    fn name(&self) -> &'static str {
        std::env::consts::OS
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

pub(crate) fn not_implemented(feature: &'static str) -> PlatformError {
    PlatformError::NotImplemented {
        feature,
        platform: std::env::consts::OS,
    }
}

/// Creates the backend for the current OS.
pub fn default_backend() -> Box<dyn PlatformBackend> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsBackend::default())
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacOsBackend::default())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Box::new(UnsupportedBackend)
    }
}
