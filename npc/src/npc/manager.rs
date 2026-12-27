//! What the service keeps of the NPCs the clients declared: their identity (a
//! Keycloak account each, the row in `npcs`), their planetary clock, and what
//! the gateway shares. The service plays no NPC itself.

use std::sync::Arc;

use serde::Serialize;
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;
use tracing::info;
use uuid::Uuid;

use crate::{
    clock::{ClockParams, PlanetClock},
    config::Config,
    crypto::PasswordBox,
    db,
    error::Result,
    events::EventSink,
    keycloak::{KcAdmin, TokenManager},
    npc::names::NameGenerator,
    resources_dynamic::PlanetCatalogHandle,
};

/// What the gateway's bodies share.
pub struct Services {
    pub config: Arc<Config>,
    pub pool: PgPool,
    pub clock_params: Arc<ClockParams>,
    pub planets: PlanetCatalogHandle,
    pub tokens: Arc<TokenManager>,
    pub events: EventSink,
}

impl Services {
    /// The planet of an NPC (its row's, else the service default).
    pub fn planet_of(&self, planet: Option<&str>) -> String {
        planet.filter(|p| !p.is_empty()).map_or_else(|| self.config.planet_internal_name.clone(), str::to_string)
    }

    pub async fn clock_for(&self, planet: Option<&str>) -> (String, f64, PlanetClock) {
        let planet = self.planet_of(planet);
        let rotation_h = self.planets.rotation_h_or(&planet, self.config.rotation_h_fallback).await;
        let orbit = self.planets.orbit(&planet).await;
        let clock = PlanetClock::new(Arc::clone(&self.clock_params), rotation_h)
            .with_sun(orbit, self.config.colony_longitude_deg);
        (planet, rotation_h, clock)
    }
}

/// The action an NPC is running right now, as its client says.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentAction {
    pub name: String,
    /// `client` or `moderation`.
    pub source: &'static str,
    pub task_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
}

/// Live status of one NPC for the admin API.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStatus {
    /// Played by a client now.
    pub running: bool,
    /// In game.
    pub connected: bool,
    /// What its client says it does (`at_work`, `going_home`…).
    pub status: Option<String>,
    pub current_action: Option<CurrentAction>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub running_since: Option<OffsetDateTime>,
}

impl LiveStatus {
    pub fn stopped() -> Self {
        Self { running: false, connected: false, status: None, current_action: None, running_since: None }
    }
}

pub struct NpcManager {
    pub svc: Arc<Services>,
    pub kc: Arc<KcAdmin>,
    pub names: NameGenerator,
    pub passwords: PasswordBox,
}

impl NpcManager {
    pub fn new(svc: Arc<Services>, kc: Arc<KcAdmin>, names: NameGenerator, passwords: PasswordBox) -> Arc<Self> {
        Arc::new(Self { svc, kc, names, passwords })
    }

    pub fn pool(&self) -> &PgPool {
        &self.svc.pool
    }

    pub fn events(&self) -> &EventSink {
        &self.svc.events
    }

    /// Delete an NPC for good: Keycloak user and row. Its client loses it at
    /// the next roster (the caller closes its channel).
    pub async fn delete_npc(&self, id: Uuid) -> Result<()> {
        let row = db::npcs::require(self.pool(), id).await?;
        self.svc.tokens.forget(id).await;
        self.kc.delete_user(id).await?;
        db::npcs::delete(self.pool(), id).await?;
        info!(login = %row.login, "deleted NPC");
        self.events().global(
            "npc_deleted",
            format!("{} ({}) deleted", row.display_name, row.login),
            Some(json!({ "id": id })),
        );
        Ok(())
    }
}
