//! Home Assistant REST client (long-lived token).

use serde_json::{Value, json};

pub struct HaClient {
    url: String,
    token: String,
    last_error: String,
    connected: bool,
    version: String,
}

impl HaClient {
    pub fn new() -> Self {
        Self {
            url: String::new(),
            token: String::new(),
            last_error: "not configured".into(),
            connected: false,
            version: String::new(),
        }
    }

    pub fn configure(&mut self, url: &str, token: &str) {
        self.url = normalize_url(url);
        self.token = token.to_owned();
        self.connected = false;
    }

    pub fn status(&self) -> String {
        if self.connected {
            format!("connected {}", self.version)
        } else {
            self.last_error.clone()
        }
    }

    pub fn connect(&mut self) -> Result<(), String> {
        if self.url.is_empty() || self.token.is_empty() {
            self.last_error = "Home Assistant URL or token is empty".into();
            return Err(self.last_error.clone());
        }
        let value = self.get("/api/")?;
        self.version = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("API running")
            .to_owned();
        self.connected = true;
        self.last_error.clear();
        Ok(())
    }

    pub fn state(&mut self, entity: &str) -> Result<Value, String> {
        self.get(&format!("/api/states/{entity}"))
    }

    pub fn toggle(&mut self, entity: &str) -> Result<Value, String> {
        let domain = entity.split('.').next().unwrap_or("homeassistant");
        let service = match domain {
            "scene" | "script" | "button" => {
                if domain == "button" {
                    "press"
                } else {
                    "turn_on"
                }
            }
            "lock" => {
                let current = self.state(entity)?;
                if current.get("state").and_then(Value::as_str) == Some("locked") {
                    "unlock"
                } else {
                    "lock"
                }
            }
            "cover" => "toggle",
            "media_player" => "media_play_pause",
            _ => "toggle",
        };
        self.post(
            &format!("/api/services/{domain}/{service}"),
            json!({ "entity_id": entity }),
        )?;
        self.state(entity)
    }

    pub fn nudge_temp(&mut self, entity: &str, delta: f64) -> Result<Value, String> {
        let current = self.state(entity)?;
        let temp = current
            .pointer("/attributes/temperature")
            .and_then(Value::as_f64)
            .or_else(|| {
                current
                    .pointer("/attributes/target_temp_high")
                    .and_then(Value::as_f64)
            })
            .unwrap_or(20.0);
        self.post(
            "/api/services/climate/set_temperature",
            json!({ "entity_id": entity, "temperature": temp + delta }),
        )?;
        self.state(entity)
    }

    fn get(&mut self, path: &str) -> Result<Value, String> {
        let url = format!("{}{path}", self.url);
        match ureq::get(&url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("Content-Type", "application/json")
            .call()
        {
            Ok(resp) => resp.into_json().map_err(|e| e.to_string()),
            Err(e) => {
                self.connected = false;
                self.last_error = e.to_string();
                Err(self.last_error.clone())
            }
        }
    }

    fn post(&mut self, path: &str, body: Value) -> Result<Value, String> {
        let url = format!("{}{path}", self.url);
        match ureq::post(&url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .send_json(body)
        {
            Ok(resp) => resp.into_json().or_else(|_| Ok(Value::Null)).map_err(|e: ureq::Error| e.to_string()),
            Err(e) => {
                self.connected = false;
                self.last_error = e.to_string();
                Err(self.last_error.clone())
            }
        }
    }
}

fn normalize_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        format!(
            "{}://{}{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or(""),
            parsed
                .port()
                .map(|p| format!(":{p}"))
                .unwrap_or_default()
        )
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_path_from_ha_url() {
        assert_eq!(
            normalize_url("http://homeassistant.local:8123/lovelace/0"),
            "http://homeassistant.local:8123"
        );
    }
}
