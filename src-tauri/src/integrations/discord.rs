//! Discord desktop control.
//!
//! When a client id is configured the app talks to Discord's local IPC socket
//! (`discord-ipc-0` … `discord-ipc-9`). Otherwise Mic Mute / Deafen fall back
//! to Discord's default shortcuts so the keys still do something.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::{Value, json};

pub struct DiscordClient {
    client_id: String,
    client_secret: String,
    token: String,
    last_error: String,
    muted: bool,
    deafened: bool,
}

impl DiscordClient {
    pub fn new() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            token: String::new(),
            last_error: "not linked".into(),
            muted: false,
            deafened: false,
        }
    }

    pub fn configure(&mut self, client_id: &str, client_secret: &str, token: &str) {
        self.client_id = client_id.to_owned();
        self.client_secret = client_secret.to_owned();
        self.token = token.to_owned();
    }

    pub fn status(&self) -> String {
        if self.client_id.is_empty() {
            "using default Discord shortcuts (link a Discord app for live state)".into()
        } else if self.last_error.is_empty() {
            "linked".into()
        } else {
            self.last_error.clone()
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }
    pub fn deafened(&self) -> bool {
        self.deafened
    }

    pub fn toggle_mute(&mut self) -> Result<bool, String> {
        match self.rpc("SET_VOICE_SETTINGS", json!({ "mute": !self.muted })) {
            Ok(v) => {
                self.muted = v
                    .pointer("/data/mute")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.muted);
                Ok(self.muted)
            }
            Err(e) => {
                self.last_error = e;
                Err("fallback".into())
            }
        }
    }

    pub fn toggle_deafen(&mut self) -> Result<bool, String> {
        match self.rpc("SET_VOICE_SETTINGS", json!({ "deaf": !self.deafened })) {
            Ok(v) => {
                self.deafened = v
                    .pointer("/data/deaf")
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.deafened);
                Ok(self.deafened)
            }
            Err(e) => {
                self.last_error = e;
                Err("fallback".into())
            }
        }
    }

    pub fn leave(&mut self) -> Result<(), String> {
        self.rpc(
            "SELECT_VOICE_CHANNEL",
            json!({ "channel_id": Value::Null, "force": true }),
        )
        .map(|_| ())
    }

    pub fn voice_label(&mut self) -> String {
        match self.rpc("GET_SELECTED_VOICE_CHANNEL", json!({})) {
            Ok(v) => v
                .pointer("/data/name")
                .and_then(Value::as_str)
                .unwrap_or("VOICE")
                .to_owned(),
            Err(_) => "VOICE".into(),
        }
    }

    fn rpc(&mut self, cmd: &str, args: Value) -> Result<Value, String> {
        if self.client_id.is_empty() {
            return Err("Discord client id is empty".into());
        }
        let mut stream = connect_ipc()?;
        handshake(&mut stream, &self.client_id)?;
        if !self.token.is_empty() {
            let _ = send_frame(
                &mut stream,
                1,
                &json!({
                    "cmd": "AUTHENTICATE",
                    "args": { "access_token": self.token },
                    "nonce": "auth"
                }),
            );
            let _ = read_frame(&mut stream);
        }
        send_frame(
            &mut stream,
            1,
            &json!({ "cmd": cmd, "args": args, "nonce": cmd }),
        )?;
        let reply = read_frame(&mut stream)?;
        self.last_error.clear();
        Ok(reply)
    }
}

trait IpcStream: Read + Write {}
impl<T: Read + Write> IpcStream for T {}

fn connect_ipc() -> Result<Box<dyn IpcStream>, String> {
    for i in 0..10 {
        if let Ok(stream) = open_ipc(i) {
            return Ok(stream);
        }
    }
    Err("Discord desktop is not running".into())
}

#[cfg(unix)]
fn open_ipc(index: u8) -> Result<Box<dyn IpcStream>, String> {
    use std::os::unix::net::UnixStream;
    let name = format!("discord-ipc-{index}");
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        candidates.push(std::path::PathBuf::from(dir).join(&name));
    }
    if let Ok(dir) = std::env::var("TMPDIR") {
        candidates.push(std::path::PathBuf::from(dir).join(&name));
    }
    candidates.push(std::path::PathBuf::from("/tmp").join(&name));
    for path in candidates {
        if let Ok(stream) = UnixStream::connect(&path) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
            return Ok(Box::new(stream));
        }
    }
    Err(format!("no {name}"))
}

#[cfg(windows)]
fn open_ipc(index: u8) -> Result<Box<dyn IpcStream>, String> {
    let path = format!(r"\\.\pipe\discord-ipc-{index}");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    Ok(Box::new(file))
}

#[cfg(not(any(unix, windows)))]
fn open_ipc(_index: u8) -> Result<Box<dyn IpcStream>, String> {
    Err("Discord IPC is not available on this platform".into())
}

fn handshake(stream: &mut dyn IpcStream, client_id: &str) -> Result<(), String> {
    send_frame(stream, 0, &json!({ "v": 1, "client_id": client_id }))?;
    let _ = read_frame(stream)?;
    Ok(())
}

fn send_frame(stream: &mut dyn IpcStream, opcode: u32, payload: &Value) -> Result<(), String> {
    let body = payload.to_string();
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(body.as_bytes());
    stream.write_all(&buf).map_err(|e| e.to_string())
}

fn read_frame(stream: &mut dyn IpcStream) -> Result<Value, String> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header).map_err(|e| e.to_string())?;
    let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    let mut body = vec![0u8; len.min(1_000_000)];
    stream.read_exact(&mut body).map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_client_id_skips_ipc() {
        let mut client = DiscordClient::new();
        assert!(client.toggle_mute().is_err());
        assert!(client.status().contains("shortcuts"));
    }
}
