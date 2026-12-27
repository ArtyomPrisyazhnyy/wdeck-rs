//! Windows implementation of [`PlatformBackend`].
//!
//! Hotkeys via `SendInput`, launching via `ShellExecuteW` / `CreateProcess`,
//! system and per-app volume via WASAPI / Core Audio.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, MAX_PATH};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl2, IAudioSessionEnumerator, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::ExitWindowsEx;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_EXTENDEDKEY, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    VK_MENU, VK_SHIFT, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL,
    SetForegroundWindow, SHOW_WINDOW_CMD,
};

use super::{
    LaunchSpec, MediaKey, NowPlaying, PlatformBackend, PlatformError, PlatformResult, VolumeStatus,
};

#[derive(Debug, Default)]
pub struct WindowsBackend;

impl WindowsBackend {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        Self
    }
}

impl PlatformBackend for WindowsBackend {
    fn name(&self) -> &'static str {
        "Windows"
    }

    fn active_app(&self) -> PlatformResult<Option<String>> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return Ok(None);
            }
            Ok(process_name_from_hwnd(hwnd))
        }
    }

    fn send_hotkey(&self, hotkey: &str) -> PlatformResult<()> {
        send_hotkey(hotkey)
    }

    fn launch_app(&self, spec: &LaunchSpec) -> PlatformResult<()> {
        if spec.focus_if_running {
            if let Some(hwnd) = find_window_for(&spec.target) {
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                }
                return Ok(());
            }
        }
        if spec.args.trim().is_empty() && spec.cwd.trim().is_empty() {
            return shell_open(&spec.target);
        }
        super::spawn_detached(&spec.target, &spec.args, &spec.cwd).or_else(|_| shell_open(&spec.target))
    }

    fn open_url(&self, url: &str) -> PlatformResult<()> {
        shell_open(url)
    }

    fn system_volume(&self) -> PlatformResult<VolumeStatus> {
        with_endpoint(|ep| unsafe {
            let level = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            let muted = ep.GetMute().unwrap_or(BOOL(0)).as_bool();
            Ok(VolumeStatus {
                level: (level * 100.0).round() as u8,
                muted,
            })
        })
    }

    fn set_system_volume(&self, volume: f32) -> PlatformResult<()> {
        with_endpoint(|ep| unsafe {
            ep.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), std::ptr::null())
                .map_err(|e| PlatformError::Other(e.to_string()))
        })
    }

    fn toggle_system_mute(&self) -> PlatformResult<VolumeStatus> {
        with_endpoint(|ep| unsafe {
            let muted = ep.GetMute().unwrap_or(BOOL(0)).as_bool();
            ep.SetMute(!muted, std::ptr::null())
                .map_err(|e| PlatformError::Other(e.to_string()))?;
            let level = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            Ok(VolumeStatus {
                level: (level * 100.0).round() as u8,
                muted: !muted,
            })
        })
    }

    fn cycle_audio_output(&self) -> PlatformResult<String> {
        // Windows has no stable public "next device" API; open the Sound control panel.
        shell_open("ms-settings:sound")?;
        Ok("Sound settings".into())
    }

    fn media_key(&self, key: MediaKey) -> PlatformResult<()> {
        let vk = match key {
            MediaKey::Previous => VK_MEDIA_PREV_TRACK,
            MediaKey::PlayPause => VK_MEDIA_PLAY_PAUSE,
            MediaKey::Next => VK_MEDIA_NEXT_TRACK,
        };
        tap_vk(vk, true)
    }

    fn now_playing(&self) -> Option<NowPlaying> {
        smtc_now_playing().ok().flatten()
    }

    fn sleep_system(&self) -> PlatformResult<()> {
        unsafe {
            if SetSuspendState(false, true, false).as_bool() {
                Ok(())
            } else {
                Err(PlatformError::Other("SetSuspendState failed".into()))
            }
        }
    }

    fn shutdown_system(&self) -> PlatformResult<()> {
        unsafe {
            ExitWindowsEx(
                windows::Win32::System::Shutdown::EWX_SHUTDOWN
                    | windows::Win32::System::Shutdown::EWX_FORCEIFHUNG,
                windows::Win32::System::Shutdown::SHTDN_REASON_MAJOR_APPLICATION,
            )
            .map_err(|e| PlatformError::Other(e.to_string()))
        }
    }

    fn app_volume(&self, process: &str) -> PlatformResult<VolumeStatus> {
        with_session(process, |vol| unsafe {
            let level = vol.GetMasterVolume().unwrap_or(0.0);
            let muted = vol.GetMute().unwrap_or(BOOL(0)).as_bool();
            Ok(VolumeStatus {
                level: (level * 100.0).round() as u8,
                muted,
            })
        })
    }

    fn nudge_app_volume(&self, process: &str, delta: i8) -> PlatformResult<VolumeStatus> {
        with_session(process, |vol| unsafe {
            let level = vol.GetMasterVolume().unwrap_or(0.0);
            let next = (level + delta as f32 / 100.0).clamp(0.0, 1.0);
            vol.SetMasterVolume(next, std::ptr::null())
                .map_err(|e| PlatformError::Other(e.to_string()))?;
            let muted = vol.GetMute().unwrap_or(BOOL(0)).as_bool();
            Ok(VolumeStatus {
                level: (next * 100.0).round() as u8,
                muted,
            })
        })
    }

    fn toggle_app_mute(&self, process: &str) -> PlatformResult<VolumeStatus> {
        with_session(process, |vol| unsafe {
            let muted = vol.GetMute().unwrap_or(BOOL(0)).as_bool();
            vol.SetMute(!muted, std::ptr::null())
                .map_err(|e| PlatformError::Other(e.to_string()))?;
            let level = vol.GetMasterVolume().unwrap_or(0.0);
            Ok(VolumeStatus {
                level: (level * 100.0).round() as u8,
                muted: !muted,
            })
        })
    }
}

fn smtc_now_playing() -> windows::core::Result<Option<NowPlaying>> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::DataReader;

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?;
    let session = manager.GetCurrentSession()?;
    let props = session.TryGetMediaPropertiesAsync()?.get()?;
    let title = props.Title()?.to_string();
    let artist = props.Artist()?.to_string();
    let playback = session.GetPlaybackInfo()?;
    let playing = playback.PlaybackStatus()?
        == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let mut artwork = Vec::new();
    if let Ok(thumb) = props.Thumbnail() {
        if let Ok(stream) = thumb.OpenReadAsync()?.get() {
            let size = stream.Size()? as u32;
            if size > 0 && size < 2_000_000 {
                let reader = DataReader::CreateDataReader(&stream)?;
                reader.LoadAsync(size)?.get()?;
                artwork.resize(size as usize, 0);
                reader.ReadBytes(&mut artwork)?;
            }
        }
    }
    if title.is_empty() && artwork.is_empty() {
        return Ok(None);
    }
    Ok(Some(NowPlaying {
        title,
        artist,
        artwork,
        playing,
    }))
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn shell_open(target: &str) -> PlatformResult<()> {
    let op = wide("open");
    let file = wide(target);
    unsafe {
        let result = ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SHOW_WINDOW_CMD(SW_SHOWNORMAL.0),
        );
        if result.0 as usize <= 32 {
            Err(PlatformError::Other(format!(
                "ShellExecute failed for {target}"
            )))
        } else {
            Ok(())
        }
    }
}

fn send_hotkey(hotkey: &str) -> PlatformResult<()> {
    let parts: Vec<&str> = hotkey
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(PlatformError::Other("empty hotkey".into()));
    }
    let mut modifiers = Vec::new();
    for part in &parts[..parts.len() - 1] {
        modifiers.push(match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => VK_CONTROL,
            "shift" => VK_SHIFT,
            "alt" | "option" => VK_MENU,
            "win" | "super" | "cmd" | "meta" => VK_LWIN,
            other => {
                return Err(PlatformError::Other(format!("unknown modifier {other}")));
            }
        });
    }
    let key = vk_from_name(parts[parts.len() - 1])
        .ok_or_else(|| PlatformError::Other(format!("unknown key in {hotkey}")))?;
    for vk in &modifiers {
        key_event(*vk, false, false)?;
    }
    tap_vk(key, is_extended(key))?;
    for vk in modifiers.iter().rev() {
        key_event(*vk, true, false)?;
    }
    Ok(())
}

fn tap_vk(vk: VIRTUAL_KEY, extended: bool) -> PlatformResult<()> {
    key_event(vk, false, extended)?;
    key_event(vk, true, extended)
}

fn key_event(vk: VIRTUAL_KEY, up: bool, extended: bool) -> PlatformResult<()> {
    let mut flags = if up { KEYEVENTF_KEYUP } else { Default::default() };
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        if SendInput(&[input], std::mem::size_of::<INPUT>() as i32) == 0 {
            return Err(PlatformError::Other("SendInput failed".into()));
        }
    }
    Ok(())
}

fn is_extended(vk: VIRTUAL_KEY) -> bool {
    matches!(
        vk,
        VK_MEDIA_NEXT_TRACK | VK_MEDIA_PREV_TRACK | VK_MEDIA_PLAY_PAUSE | VK_VOLUME_MUTE | VK_VOLUME_UP | VK_VOLUME_DOWN
    )
}

fn vk_from_name(name: &str) -> Option<VIRTUAL_KEY> {
    let n = name.to_ascii_lowercase();
    if n.len() == 1 {
        let c = n.chars().next().unwrap();
        if c.is_ascii_alphanumeric() {
            return Some(VIRTUAL_KEY(c.to_ascii_uppercase() as u16));
        }
    }
    Some(match n.as_str() {
        "enter" | "return" => VIRTUAL_KEY(0x0D),
        "tab" => VIRTUAL_KEY(0x09),
        "esc" | "escape" => VIRTUAL_KEY(0x1B),
        "space" => VIRTUAL_KEY(0x20),
        "backspace" => VIRTUAL_KEY(0x08),
        "left" => VIRTUAL_KEY(0x25),
        "up" => VIRTUAL_KEY(0x26),
        "right" => VIRTUAL_KEY(0x27),
        "down" => VIRTUAL_KEY(0x28),
        "f1" => VIRTUAL_KEY(0x70),
        "f2" => VIRTUAL_KEY(0x71),
        "f3" => VIRTUAL_KEY(0x72),
        "f4" => VIRTUAL_KEY(0x73),
        "f5" => VIRTUAL_KEY(0x74),
        "f6" => VIRTUAL_KEY(0x75),
        "f7" => VIRTUAL_KEY(0x76),
        "f8" => VIRTUAL_KEY(0x77),
        "f9" => VIRTUAL_KEY(0x78),
        "f10" => VIRTUAL_KEY(0x79),
        "f11" => VIRTUAL_KEY(0x7A),
        "f12" => VIRTUAL_KEY(0x7B),
        "plus" | "=" => VIRTUAL_KEY(0xBB),
        "minus" | "-" => VIRTUAL_KEY(0xBD),
        "volume_up" => VK_VOLUME_UP,
        "volume_down" => VK_VOLUME_DOWN,
        "volume_mute" | "mute" => VK_VOLUME_MUTE,
        "media_play" | "play" => VK_MEDIA_PLAY_PAUSE,
        "media_next" => VK_MEDIA_NEXT_TRACK,
        "media_prev" => VK_MEDIA_PREV_TRACK,
        _ => return None,
    })
}

fn default_device() -> PlatformResult<windows::Win32::Media::Audio::IMMDevice> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| PlatformError::Other(e.to_string()))?;
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| PlatformError::Other(e.to_string()))
    }
}

fn with_endpoint<T>(
    f: impl FnOnce(&IAudioEndpointVolume) -> PlatformResult<T>,
) -> PlatformResult<T> {
    let device = default_device()?;
    unsafe {
        let endpoint: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        f(&endpoint)
    }
}

fn with_session<T>(
    process: &str,
    f: impl FnOnce(&ISimpleAudioVolume) -> PlatformResult<T>,
) -> PlatformResult<T> {
    let device = default_device()?;
    unsafe {
        let manager: IAudioSessionManager2 = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        let sessions: IAudioSessionEnumerator = manager
            .GetSessionEnumerator()
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        let count = sessions
            .GetCount()
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        let want = process.to_ascii_lowercase();
        for i in 0..count {
            let control = sessions
                .GetSession(i)
                .map_err(|e| PlatformError::Other(e.to_string()))?;
            let control2: IAudioSessionControl2 = control
                .cast()
                .map_err(|e| PlatformError::Other(e.to_string()))?;
            let pid = control2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            if let Some(name) = process_image_name(pid) {
                if name.to_ascii_lowercase().contains(&want)
                    || Path::new(&name)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case(&want) || s.to_ascii_lowercase().contains(&want))
                        .unwrap_or(false)
                {
                    let volume: ISimpleAudioVolume = control
                        .cast()
                        .map_err(|e| PlatformError::Other(e.to_string()))?;
                    return f(&volume);
                }
            }
        }
    }
    Err(PlatformError::Other(format!(
        "no audio session for {process}"
    )))
}

fn process_image_name(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; MAX_PATH as usize];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        if ok.is_err() {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

unsafe fn process_name_from_hwnd(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    process_image_name(pid).and_then(|p| {
        Path::new(&p)
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
    })
}

fn find_window_for(target: &str) -> Option<HWND> {
    let want = Path::new(target)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(target)
        .to_ascii_lowercase();
    let mut found = HWND::default();
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_cb),
            LPARAM(&mut (want, &mut found) as *mut _ as isize),
        );
    }
    if found.0.is_null() {
        None
    } else {
        Some(found)
    }
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let state = &mut *(lparam.0 as *mut (String, &mut HWND));
        if let Some(name) = process_name_from_hwnd(hwnd) {
            if name.to_ascii_lowercase() == state.0 {
                *state.1 = hwnd;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
}
