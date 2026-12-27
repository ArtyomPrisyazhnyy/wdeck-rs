//! macOS implementation of [`PlatformBackend`].
//!
//! Hotkeys use `CGEvent` and need Accessibility permission. Media keys post
//! the same NX_SYSDEFINED events as the keyboard's play/next/prev keys, with
//! an AppleScript fallback for Spotify / Music. Volume uses AppleScript.
//! Launching uses `open`. Per-app mixer falls back to system volume.

use std::io::Read;
use std::process::Command;
use std::sync::{Mutex, Once};
use std::thread;
use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGKeyCode};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_graphics::{CGEvent as ObjcCGEvent, CGEventTapLocation as ObjcCGEventTapLocation};
use objc2_foundation::NSPoint;

use super::{
    LaunchSpec, MediaKey, NowPlaying, PlatformBackend, PlatformError, PlatformResult, VolumeStatus,
    unavailable,
};

/// NX_KEYTYPE_* from IOKit `ev_keymap.h`.
const NX_KEYTYPE_PLAY: i32 = 16;
const NX_KEYTYPE_NEXT: i32 = 17;
const NX_KEYTYPE_PREVIOUS: i32 = 18;
const NX_SUBTYPE_AUX_CONTROL_BUTTONS: i16 = 8;
const NX_KEYDOWN: i32 = 0x0a;
const NX_KEYUP: i32 = 0x0b;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef) -> bool;
}

static PROMPT_ACCESSIBILITY: Once = Once::new();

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

    fn now_playing(&self) -> Option<NowPlaying> {
        now_playing_from_players()
    }

    fn media_key(&self, key: MediaKey) -> PlatformResult<()> {
        // Hardware media keys are NX_SYSDEFINED events, not Cmd+Arrow / Space.
        // Those shortcuts only work while Music or Spotify is focused, and
        // CGEventPost is ignored unless this process has Accessibility.
        if accessibility_trusted() {
            return post_hid_media_key(key).or_else(|_| control_running_player(key));
        }
        prompt_accessibility();
        control_running_player(key).or_else(|player_err| {
            let _ = post_hid_media_key(key);
            Err(PlatformError::Other(format!(
                "{player_err}. Grant Accessibility to wdeck in System Settings › Privacy & Security so PREV/NEXT can send media keys"
            )))
        })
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
        // macOS has no public per-app mixer, so App Volume keys drive the output device.
        self.system_volume()
    }

    fn nudge_app_volume(&self, process: &str, delta: i8) -> PlatformResult<VolumeStatus> {
        let current = self.app_volume(process)?;
        let next = (current.level as i16 + delta as i16).clamp(0, 100) as u8;
        self.set_system_volume(next as f32 / 100.0)?;
        Ok(VolumeStatus {
            level: next,
            muted: current.muted,
        })
    }

    fn toggle_app_mute(&self, _process: &str) -> PlatformResult<VolumeStatus> {
        self.toggle_system_mute()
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

static NOW_PLAYING_CACHE: Mutex<Option<(Instant, Option<NowPlaying>)>> = Mutex::new(None);

fn now_playing_from_players() -> Option<NowPlaying> {
    if let Ok(guard) = NOW_PLAYING_CACHE.lock() {
        if let Some((at, info)) = guard.as_ref() {
            if at.elapsed() < Duration::from_millis(700) {
                return info.clone();
            }
        }
    }
    let info = query_now_playing();
    if let Ok(mut guard) = NOW_PLAYING_CACHE.lock() {
        *guard = Some((Instant::now(), info.clone()));
    }
    info
}

fn query_now_playing() -> Option<NowPlaying> {
    // macOS 15.4+ only answers MediaRemote to Apple-signed processes, so the
    // query runs inside /usr/bin/swift. That sees Music, Spotify and browsers.
    if let Some(info) = swift_now_playing() {
        if !info.title.is_empty() || !info.artwork.is_empty() {
            return Some(info);
        }
    }
    let mut paused = None;
    for app in ["Spotify", "Music"] {
        if let Some(info) = player_now_playing(app) {
            if info.playing {
                return Some(info);
            }
            if paused.is_none() {
                paused = Some(info);
            }
        }
    }
    paused
}

fn swift_now_playing() -> Option<NowPlaying> {
    const SCRIPT: &str = r#"
import Foundation
typealias GetInfoFn = @convention(c) (DispatchQueue, @escaping (NSDictionary?) -> Void) -> Void
guard let handle = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_NOW),
      let sym = dlsym(handle, "MRMediaRemoteGetNowPlayingInfo") else { exit(0) }
let fn = unsafeBitCast(sym, to: GetInfoFn.self)
let sem = DispatchSemaphore(value: 0)
fn(DispatchQueue.global()) { info in
    let title = (info?["kMRMediaRemoteNowPlayingInfoTitle"] as? String) ?? ""
    let artist = (info?["kMRMediaRemoteNowPlayingInfoArtist"] as? String) ?? ""
    let rate = (info?["kMRMediaRemoteNowPlayingInfoPlaybackRate"] as? Double) ?? 0
    let art = (info?["kMRMediaRemoteNowPlayingInfoArtworkData"] as? Data)?.base64EncodedString() ?? ""
    print(title.replacingOccurrences(of: "\n", with: " "))
    print(artist.replacingOccurrences(of: "\n", with: " "))
    print(rate > 0 ? "1" : "0")
    print(art)
    sem.signal()
}
if sem.wait(timeout: .now() + 1.5) == .timedOut { exit(0) }
"#;
    let out = Command::new("/usr/bin/swift")
        .args(["-e", SCRIPT])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let title = lines.next().unwrap_or("").trim().to_owned();
    let artist = lines.next().unwrap_or("").trim().to_owned();
    let playing = lines.next().unwrap_or("").trim() == "1";
    let artwork = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|b64| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).ok())
        .unwrap_or_default();
    if title.is_empty() && artwork.is_empty() {
        return None;
    }
    Some(NowPlaying {
        title,
        artist,
        artwork,
        playing,
    })
}

fn player_now_playing(app: &str) -> Option<NowPlaying> {
    if !app_is_running(app) {
        return None;
    }
    if app == "Spotify" {
        spotify_now_playing()
    } else {
        music_now_playing()
    }
}

fn spotify_now_playing() -> Option<NowPlaying> {
    let out = Command::new("osascript")
        .args([
            "-e",
            r#"tell application "Spotify"
  if player state is stopped then return ""
  return (player state as string) & linefeed & (name of current track) & linefeed & (artist of current track) & linefeed & (artwork url of current track)
end tell"#,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let state = lines.next()?.trim();
    if state.is_empty() {
        return None;
    }
    let title = lines.next().unwrap_or("").trim().to_owned();
    let artist = lines.next().unwrap_or("").trim().to_owned();
    let url = lines.next().unwrap_or("").trim();
    let artwork = if url.starts_with("http") {
        download_artwork(url).unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(NowPlaying {
        title,
        artist,
        artwork,
        playing: state.eq_ignore_ascii_case("playing"),
    })
}

fn music_now_playing() -> Option<NowPlaying> {
    let path = std::env::temp_dir().join("wdeck-rs-nowplaying.art");
    let path_str = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        r#"tell application "Music"
  if player state is stopped then return ""
  set trackName to name of current track
  set trackArtist to artist of current track
  set playerState to player state as string
  try
    set artData to raw data of artwork 1 of current track
    set outFile to POSIX file "{path_str}"
    set f to open for access outFile with write permission
    set eof of f to 0
    write artData to f
    close access f
  on error
    try
      close access (POSIX file "{path_str}")
    end try
  end try
  return playerState & linefeed & trackName & linefeed & trackArtist
end tell"#
    );
    let _ = std::fs::remove_file(&path);
    let out = Command::new("osascript").args(["-e", &script]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let state = lines.next()?.trim();
    if state.is_empty() {
        return None;
    }
    let title = lines.next().unwrap_or("").trim().to_owned();
    let artist = lines.next().unwrap_or("").trim().to_owned();
    let artwork = std::fs::read(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    Some(NowPlaying {
        title,
        artist,
        artwork,
        playing: state.eq_ignore_ascii_case("playing"),
    })
}

fn download_artwork(url: &str) -> Option<Vec<u8>> {
    let resp = ureq::get(url).timeout(Duration::from_secs(3)).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(2_000_000)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

fn prompt_accessibility() {
    PROMPT_ACCESSIBILITY.call_once(|| {
        let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
        let value = CFBoolean::true_value();
        let options = CFDictionary::from_CFType_pairs(&[(
            key.as_CFType(),
            value.as_CFType(),
        )]);
        unsafe {
            AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef());
        }
    });
}

fn nx_media_key(key: MediaKey) -> i32 {
    match key {
        MediaKey::PlayPause => NX_KEYTYPE_PLAY,
        MediaKey::Next => NX_KEYTYPE_NEXT,
        MediaKey::Previous => NX_KEYTYPE_PREVIOUS,
    }
}

fn post_hid_media_key(key: MediaKey) -> PlatformResult<()> {
    let nx_key = nx_media_key(key);
    post_nx_aux_key(nx_key, true)?;
    thread::sleep(Duration::from_millis(1));
    post_nx_aux_key(nx_key, false)
}

fn post_nx_aux_key(nx_key: i32, down: bool) -> PlatformResult<()> {
    autoreleasepool(|_| {
        let cg_event = nx_aux_cgevent(nx_key, down)?;
        ObjcCGEvent::post(ObjcCGEventTapLocation::HIDEventTap, Some(&cg_event));
        Ok(())
    })
}

fn nx_aux_cgevent(
    nx_key: i32,
    down: bool,
) -> PlatformResult<objc2::rc::Retained<ObjcCGEvent>> {
    let state = if down { NX_KEYDOWN } else { NX_KEYUP };
    let flags = NSEventModifierFlags((state as usize) << 8);
    let data1 = ((nx_key as isize) << 16) | ((state as isize) << 8);
    let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::SystemDefined,
        NSPoint { x: 0.0, y: 0.0 },
        flags,
        0.0,
        0,
        None,
        NX_SUBTYPE_AUX_CONTROL_BUTTONS,
        data1,
        -1,
    )
    .ok_or_else(|| PlatformError::Other("failed to create macOS media key event".into()))?;
    event
        .CGEvent()
        .ok_or_else(|| PlatformError::Other("macOS media key event has no CGEvent".into()))
}

fn control_running_player(key: MediaKey) -> PlatformResult<()> {
    let command = match key {
        MediaKey::Previous => "previous track",
        MediaKey::PlayPause => "playpause",
        MediaKey::Next => "next track",
    };
    for app in ["Spotify", "Music", "iTunes", "VLC"] {
        if app_is_running(app) {
            let player_command = if app == "VLC" {
                match key {
                    MediaKey::Previous => "previous",
                    MediaKey::PlayPause => "play",
                    MediaKey::Next => "next",
                }
            } else {
                command
            };
            return run_player_command(app, player_command);
        }
    }
    Err(PlatformError::Other(
        "no running Spotify/Music player; grant Accessibility so media keys can be posted".into(),
    ))
}

fn app_is_running(name: &str) -> bool {
    Command::new("osascript")
        .args(["-e", &format!("application \"{name}\" is running")])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "true")
        .unwrap_or(false)
}

fn run_player_command(app: &str, command: &str) -> PlatformResult<()> {
    let script = format!("tell application \"{app}\" to {command}");
    let out = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| PlatformError::Other(e.to_string()))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(PlatformError::Other(if err.is_empty() {
            format!("{app} rejected {command}")
        } else {
            err
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_keys_map_to_nx_hid_codes() {
        assert_eq!(nx_media_key(MediaKey::PlayPause), 16);
        assert_eq!(nx_media_key(MediaKey::Next), 17);
        assert_eq!(nx_media_key(MediaKey::Previous), 18);
    }

    #[test]
    fn now_playing_query_does_not_panic() {
        let info = MacOsBackend::new().now_playing();
        if let Some(now) = info {
            assert!(
                !now.title.is_empty() || !now.artwork.is_empty(),
                "now playing should include a title or artwork"
            );
        }
    }

    #[test]
    fn media_events_build_off_the_main_thread() {
        let built = thread::spawn(|| {
            autoreleasepool(|_| {
                nx_aux_cgevent(NX_KEYTYPE_NEXT, true).is_ok()
                    && nx_aux_cgevent(NX_KEYTYPE_PREVIOUS, false).is_ok()
            })
        })
        .join()
        .expect("media-key thread panicked");
        assert!(built, "NSEvent media keys should be creatable off the main thread");
    }
}
