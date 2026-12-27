//! OS integration (active app, hotkeys, launching apps, system volume).
//!
//! Each OS implements [`PlatformBackend`]; the UI and action engine only see
//! the trait, so Windows- and macOS-specific code stays isolated here.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use std::process::{Command, Stdio};

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("{feature} is not implemented on {platform} yet")]
    #[allow(dead_code)]
    NotImplemented {
        feature: &'static str,
        platform: &'static str,
    },
    #[error("{feature} is not available on {platform}: {reason}")]
    Unavailable {
        feature: &'static str,
        platform: &'static str,
        reason: String,
    },
    #[error("platform error: {0}")]
    Other(String),
}

pub type PlatformResult<T> = Result<T, PlatformError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Previous,
    PlayPause,
    Next,
}

#[derive(Clone, Debug, Default)]
pub struct VolumeStatus {
    pub level: u8,
    pub muted: bool,
}

/// Current media session used by the Play key album-art tile.
#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub artwork: Vec<u8>,
    /// Playback state from the OS session. The Play tile stamp ignores this so
    /// pause/resume does not redraw the deck; backends still record it.
    #[allow(dead_code)]
    pub playing: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LaunchSpec {
    pub target: String,
    pub args: String,
    pub cwd: String,
    pub focus_if_running: bool,
}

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
    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()>;

    fn open_url(&self, url: &str) -> PlatformResult<()> {
        self.launch_app(&LaunchSpec {
            target: url.to_owned(),
            focus_if_running: false,
            ..LaunchSpec::default()
        })
    }

    fn system_volume(&self) -> PlatformResult<VolumeStatus>;
    fn set_system_volume(&self, volume: f32) -> PlatformResult<()>;
    fn nudge_system_volume(&self, delta: i8) -> PlatformResult<VolumeStatus> {
        let current = self.system_volume()?;
        let next = (current.level as i16 + delta as i16).clamp(0, 100) as u8;
        self.set_system_volume(next as f32 / 100.0)?;
        Ok(VolumeStatus {
            level: next,
            muted: current.muted,
        })
    }
    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus>;
    fn cycle_audio_output(&self) -> PlatformResult<String>;
    fn media_key(&self, key: MediaKey) -> PlatformResult<()>;
    /// Album art and track info for whatever is playing, if the OS exposes it.
    fn now_playing(&self) -> Option<NowPlaying> {
        None
    }
    fn sleep_system(&self) -> PlatformResult<()>;
    fn shutdown_system(&self) -> PlatformResult<()>;

    fn app_volume(&self, process: &str) -> PlatformResult<VolumeStatus>;
    fn nudge_app_volume(&self, process: &str, delta: i8) -> PlatformResult<VolumeStatus>;
    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus>;
}

/// Fallback backend for platforms without a native implementation.
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub struct UnsupportedBackend;

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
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

    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()> {
        spawn_detached(&spec.target, &spec.args, &spec.cwd)
    }

    fn system_volume(&self) -> PlatformResult<VolumeStatus> {
        Err(not_implemented("system_volume"))
    }

    fn set_system_volume(&self, _volume: f32) -> PlatformResult<()> {
        Err(not_implemented("set_system_volume"))
    }

    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus> {
        Err(not_implemented("toggle_system_mute"))
    }

    fn cycle_audio_output(&self) -> PlatformResult<String> {
        Err(not_implemented("cycle_audio_output"))
    }

    fn media_key(&self, _key: MediaKey) -> PlatformResult<()> {
        Err(not_implemented("media_key"))
    }

    fn sleep_system(&self) -> PlatformResult<()> {
        Err(not_implemented("sleep_system"))
    }

    fn shutdown_system(&self) -> PlatformResult<()> {
        Err(not_implemented("shutdown_system"))
    }

    fn app_volume(&self, _process: &str) -> PlatformResult<VolumeStatus> {
        Err(unavailable(
            "app_volume",
            "per-app mixer needs Windows WASAPI",
        ))
    }

    fn nudge_app_volume(&self, process: &str, _delta: i8) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }

    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(crate) fn not_implemented(feature: &'static str) -> PlatformError {
    PlatformError::NotImplemented {
        feature,
        platform: std::env::consts::OS,
    }
}

pub(crate) fn unavailable(feature: &'static str, reason: &str) -> PlatformError {
    PlatformError::Unavailable {
        feature,
        platform: std::env::consts::OS,
        reason: reason.to_owned(),
    }
}

pub(crate) fn spawn_detached(target: &str, args: &str, cwd: &str) -> PlatformResult<()> {
    if target.is_empty() {
        return Err(PlatformError::Other("launch target is empty".into()));
    }
    let mut cmd = Command::new(target);
    if !args.trim().is_empty() {
        cmd.args(split_args(args));
    }
    if !cwd.trim().is_empty() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| PlatformError::Other(format!("cannot launch {target}: {e}")))
}

pub(crate) fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    for ch in args.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Creates the backend for the current OS.
pub fn default_backend() -> Box<dyn PlatformBackend> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsBackend::new())
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacOsBackend::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxBackend::new())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Box::new(UnsupportedBackend)
    }
}

/// Records calls so the action engine can be unit-tested without touching the OS.
#[cfg(test)]
pub struct RecordingBackend {
    pub calls: std::sync::Mutex<Vec<String>>,
    pub volume: std::sync::Mutex<VolumeStatus>,
}

#[cfg(test)]
impl Default for RecordingBackend {
    fn default() -> Self {
        Self {
            calls: std::sync::Mutex::new(Vec::new()),
            volume: std::sync::Mutex::new(VolumeStatus {
                level: 40,
                muted: false,
            }),
        }
    }
}

#[cfg(test)]
impl RecordingBackend {
    fn push(&self, call: impl Into<String>) {
        self.calls.lock().unwrap().push(call.into());
    }

    pub fn recorded(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl PlatformBackend for RecordingBackend {
    fn name(&self) -> &'static str {
        "test"
    }
    fn active_app(&self) -> PlatformResult<Option<String>> {
        Ok(Some("test.exe".into()))
    }
    fn send_hotkey(&self, hotkey: &str) -> PlatformResult<()> {
        self.push(format!("hotkey:{hotkey}"));
        Ok(())
    }
    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()> {
        self.push(format!("launch:{}", spec.target));
        Ok(())
    }
    fn system_volume(&self) -> PlatformResult<VolumeStatus> {
        Ok(self.volume.lock().unwrap().clone())
    }
    fn set_system_volume(&self, volume: f32) -> PlatformResult<()> {
        self.volume.lock().unwrap().level = (volume * 100.0).round() as u8;
        self.push(format!("vol:{volume}"));
        Ok(())
    }
    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus> {
        let mut v = self.volume.lock().unwrap();
        v.muted = !v.muted;
        self.push("mute");
        Ok(v.clone())
    }
    fn cycle_audio_output(&self) -> PlatformResult<String> {
        self.push("audio-cycle");
        Ok("Speakers".into())
    }
    fn media_key(&self, key: MediaKey) -> PlatformResult<()> {
        self.push(format!("media:{key:?}"));
        Ok(())
    }
    fn sleep_system(&self) -> PlatformResult<()> {
        self.push("sleep");
        Ok(())
    }
    fn shutdown_system(&self) -> PlatformResult<()> {
        self.push("shutdown");
        Ok(())
    }
    fn app_volume(&self, process: &str) -> PlatformResult<VolumeStatus> {
        self.push(format!("app-vol:{process}"));
        Ok(VolumeStatus {
            level: 25,
            muted: false,
        })
    }
    fn nudge_app_volume(&self, process: &str, delta: i8) -> PlatformResult<VolumeStatus> {
        self.push(format!("app-nudge:{process}:{delta}"));
        Ok(VolumeStatus {
            level: 30,
            muted: false,
        })
    }
    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus> {
        self.push(format!("app-mute:{process}"));
        Ok(VolumeStatus {
            level: 30,
            muted: true,
        })
    }
}
