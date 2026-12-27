//! OBS Studio, Home Assistant and Discord clients used by key actions.

pub mod discord;
pub mod homeassistant;
pub mod obs;

use serde::Serialize;

use crate::state::IntegrationsConfig;

#[derive(Clone, Debug, Default, Serialize)]
pub struct IntegrationStatus {
    pub obs: String,
    pub home_assistant: String,
    pub discord: String,
}

pub struct Integrations {
    pub obs: obs::ObsClient,
    pub ha: homeassistant::HaClient,
    pub discord: discord::DiscordClient,
}

impl Integrations {
    pub fn new() -> Self {
        Self {
            obs: obs::ObsClient::new(),
            ha: homeassistant::HaClient::new(),
            discord: discord::DiscordClient::new(),
        }
    }

    pub fn apply(&mut self, cfg: &IntegrationsConfig) {
        self.obs.configure(&cfg.obs_host, cfg.obs_port, &cfg.obs_password);
        self.ha.configure(&cfg.ha_url, &cfg.ha_token);
        self.discord
            .configure(&cfg.discord_client_id, &cfg.discord_client_secret, &cfg.discord_token);
    }

    pub fn status(&self) -> IntegrationStatus {
        IntegrationStatus {
            obs: self.obs.status(),
            home_assistant: self.ha.status(),
            discord: self.discord.status(),
        }
    }
}
