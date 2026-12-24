//! OBS WebSocket v5 client (JSON over `ws://host:port`).

use std::net::TcpStream;
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub struct ObsClient {
    host: String,
    port: u16,
    password: String,
    socket: Option<WebSocket<MaybeTlsStream<TcpStream>>>,
    last_error: String,
    recording: bool,
    streaming: bool,
    program_scene: String,
}

impl ObsClient {
    pub fn new() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 4455,
            password: String::new(),
            socket: None,
            last_error: "not connected".into(),
            recording: false,
            streaming: false,
            program_scene: String::new(),
        }
    }

    pub fn configure(&mut self, host: &str, port: u16, password: &str) {
        let host = if host.trim().is_empty() {
            "127.0.0.1"
        } else {
            host.trim()
        };
        if self.host != host || self.port != port || self.password != password {
            self.socket = None;
        }
        self.host = host.to_owned();
        self.port = if port == 0 { 4455 } else { port };
        self.password = password.to_owned();
    }

    pub fn status(&self) -> String {
        if self.socket.is_some() {
            format!("connected to {}:{}", self.host, self.port)
        } else {
            self.last_error.clone()
        }
    }

    pub fn recording(&self) -> bool {
        self.recording
    }
    pub fn streaming(&self) -> bool {
        self.streaming
    }
    pub fn program_scene(&self) -> &str {
        &self.program_scene
    }

    pub fn connect(&mut self) -> Result<(), String> {
        let url = format!("ws://{}:{}", self.host, self.port);
        let request = url
            .into_client_request()
            .map_err(|e| format!("OBS URL: {e}"))?;
        let (mut socket, _) =
            tungstenite::connect(request).map_err(|e| format!("OBS connect: {e}"))?;
        if let MaybeTlsStream::Plain(stream) = socket.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        }
        let hello = read_json(&mut socket)?;
        if hello.get("op").and_then(Value::as_i64) != Some(0) {
            return Err("OBS did not send Hello".into());
        }
        let mut identify = json!({ "op": 1, "d": { "rpcVersion": 1 } });
        if let Some(auth) = hello.pointer("/d/authentication") {
            let salt = auth.get("salt").and_then(Value::as_str).unwrap_or("");
            let challenge = auth.get("challenge").and_then(Value::as_str).unwrap_or("");
            identify["d"]["authentication"] =
                Value::String(obs_auth(&self.password, salt, challenge));
        }
        socket
            .send(Message::Text(identify.to_string().into()))
            .map_err(|e| e.to_string())?;
        let identified = read_json(&mut socket)?;
        if identified.get("op").and_then(Value::as_i64) != Some(2) {
            return Err(format!("OBS identify failed: {identified}"));
        }
        self.socket = Some(socket);
        self.last_error.clear();
        let _ = self.refresh();
        Ok(())
    }

    fn ensure(&mut self) -> Result<(), String> {
        if self.socket.is_none() {
            self.connect()?;
        }
        Ok(())
    }

    pub fn refresh(&mut self) -> Result<(), String> {
        self.ensure()?;
        if let Ok(v) = self.request("GetRecordStatus", json!({})) {
            self.recording = v
                .pointer("/responseData/outputActive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
        if let Ok(v) = self.request("GetStreamStatus", json!({})) {
            self.streaming = v
                .pointer("/responseData/outputActive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
        if let Ok(v) = self.request("GetCurrentProgramScene", json!({})) {
            self.program_scene = v
                .pointer("/responseData/currentProgramSceneName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
        }
        Ok(())
    }

    pub fn set_scene(&mut self, scene: &str) -> Result<(), String> {
        self.request("SetCurrentProgramScene", json!({ "sceneName": scene }))?;
        self.program_scene = scene.to_owned();
        Ok(())
    }

    pub fn toggle_record(&mut self) -> Result<bool, String> {
        self.request("ToggleRecord", json!({}))?;
        self.refresh()?;
        Ok(self.recording)
    }

    pub fn toggle_stream(&mut self) -> Result<bool, String> {
        self.request("ToggleStream", json!({}))?;
        self.refresh()?;
        Ok(self.streaming)
    }

    pub fn toggle_mute(&mut self, source: &str) -> Result<bool, String> {
        let current = self.request("GetInputMute", json!({ "inputName": source }))?;
        let muted = current
            .pointer("/responseData/inputMuted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.request(
            "SetInputMute",
            json!({ "inputName": source, "inputMuted": !muted }),
        )?;
        Ok(!muted)
    }

    pub fn input_muted(&mut self, source: &str) -> Result<bool, String> {
        let current = self.request("GetInputMute", json!({ "inputName": source }))?;
        Ok(current
            .pointer("/responseData/inputMuted")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    fn request(&mut self, kind: &str, data: Value) -> Result<Value, String> {
        self.ensure()?;
        let socket = self.socket.as_mut().ok_or("OBS not connected")?;
        let id = format!("{kind}-{}", now_id());
        let msg = json!({
            "op": 6,
            "d": { "requestType": kind, "requestId": id, "requestData": data }
        });
        if let Err(e) = socket.send(Message::Text(msg.to_string().into())) {
            self.socket = None;
            self.last_error = e.to_string();
            return Err(self.last_error.clone());
        }
        loop {
            let value = match read_json(socket) {
                Ok(v) => v,
                Err(e) => {
                    self.socket = None;
                    self.last_error = e.clone();
                    return Err(e);
                }
            };
            if value.get("op").and_then(Value::as_i64) == Some(7)
                && value.pointer("/d/requestId").and_then(Value::as_str) == Some(id.as_str())
            {
                let ok = value
                    .pointer("/d/requestStatus/result")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !ok {
                    let comment = value
                        .pointer("/d/requestStatus/comment")
                        .and_then(Value::as_str)
                        .unwrap_or("OBS request failed");
                    return Err(comment.to_owned());
                }
                return Ok(value.get("d").cloned().unwrap_or(Value::Null));
            }
        }
    }
}

fn read_json(socket: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> Result<Value, String> {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                return serde_json::from_str(&text).map_err(|e| e.to_string());
            }
            Ok(Message::Ping(p)) => {
                let _ = socket.send(Message::Pong(p));
            }
            Ok(Message::Close(_)) => return Err("OBS closed the socket".into()),
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    let secret = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(challenge.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

fn now_id() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obs_auth_is_stable() {
        let a = obs_auth("pass", "salt", "challenge");
        let b = obs_auth("pass", "salt", "challenge");
        assert_eq!(a, b);
        assert_ne!(a, obs_auth("other", "salt", "challenge"));
    }
}
