//! Linux fallback used on CI and developer machines. Volume goes through
//! PulseAudio/`pactl` when it is installed; hotkeys use `xdotool` when present.

use std::process::Command;

use super::{
    LaunchSpec, MediaKey, PlatformBackend, PlatformError, PlatformResult, VolumeStatus,
    spawn_detached, unavailable,
};

#[derive(Debug, Default)]
pub struct LinuxBackend;

impl LinuxBackend {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for LinuxBackend {
    fn name(&self) -> &'static str {
        "Linux"
    }

    fn active_app(&self) -> PlatformResult<Option<String>> {
        let output = Command::new("xdotool")
            .args(["getactivewindow", "getwindowname"])
            .output();
        match output {
            Ok(out) if out.status.success() => {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                Ok((!name.is_empty()).then_some(name))
            }
            _ => Ok(None),
        }
    }

    fn send_hotkey(&self, hotkey: &str) -> PlatformResult<()> {
        let combo = hotkey.replace('+', "+");
        let status = Command::new("xdotool")
            .args(["key", "--clearmodifiers", &combo])
            .status()
            .map_err(|e| unavailable("send_hotkey", &format!("xdotool: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(unavailable("send_hotkey", "xdotool failed"))
        }
    }

    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()> {
        if spec.target.contains("://") {
            return self.open_url(&spec.target);
        }
        let _ = spec.focus_if_running;
        spawn_detached(&spec.target, &spec.args, &spec.cwd).or_else(|_| {
            Command::new("xdg-open")
                .arg(&spec.target)
                .spawn()
                .map(|_| ())
                .map_err(|e| PlatformError::Other(e.to_string()))
        })
    }

    fn open_url(&self, url: &str) -> PlatformResult<()> {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn system_volume(&self) -> PlatformResult<VolumeStatus> {
        pactl_volume()
    }

    fn set_system_volume(&self, volume: f32) -> PlatformResult<()> {
        let pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
        run_pactl(&["set-sink-volume", "@DEFAULT_SINK@", &format!("{pct}%")])
    }

    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus> {
        run_pactl(&["set-sink-mute", "@DEFAULT_SINK@", "toggle"])?;
        pactl_volume()
    }

    fn cycle_audio_output(&self) -> PlatformResult<String> {
        Err(unavailable(
            "cycle_audio_output",
            "use the desktop sound settings on Linux",
        ))
    }

    fn media_key(&self, key: MediaKey) -> PlatformResult<()> {
        let code = match key {
            MediaKey::Previous => "XF86AudioPrev",
            MediaKey::PlayPause => "XF86AudioPlay",
            MediaKey::Next => "XF86AudioNext",
        };
        self.send_hotkey(code)
    }

    fn sleep_system(&self) -> PlatformResult<()> {
        Command::new("systemctl")
            .arg("suspend")
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn shutdown_system(&self) -> PlatformResult<()> {
        Command::new("systemctl")
            .arg("poweroff")
            .spawn()
            .map(|_| ())
            .map_err(|e| PlatformError::Other(e.to_string()))
    }

    fn app_volume(&self, _process: &str) -> PlatformResult<VolumeStatus> {
        Err(unavailable(
            "app_volume",
            "per-app mixer is implemented on Windows via WASAPI",
        ))
    }

    fn nudge_app_volume(&self, process: &str, _delta: i8) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }

    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus> {
        self.app_volume(process)
    }
}

fn run_pactl(args: &[&str]) -> PlatformResult<()> {
    let status = Command::new("pactl")
        .args(args)
        .status()
        .map_err(|e| unavailable("volume", &format!("pactl: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(unavailable("volume", "pactl failed"))
    }
}

fn pactl_volume() -> PlatformResult<VolumeStatus> {
    let out = Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
        .map_err(|e| unavailable("volume", &format!("pactl: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let level = text
        .split('/')
        .nth(1)
        .and_then(|s| s.trim().trim_end_matches('%').trim().parse().ok())
        .unwrap_or(0);
    let mute = Command::new("pactl")
        .args(["get-sink-mute", "@DEFAULT_SINK@"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("yes"))
        .unwrap_or(false);
    Ok(VolumeStatus {
        level,
        muted: mute,
    })
}
