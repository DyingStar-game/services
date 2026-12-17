//! Damaged objects (ADR 0022), for the game server: it reports the objects Charpy damaged under the
//! threshold, the ones repaired and the ones gone, and is told which reports are open on the planet.

use axum::{extract::State, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::{Caller, ROLE_DELIVER};
use crate::db::{catalog, damages, world};
use crate::error::Result;
use crate::routes::machines::Position;
use crate::simulation::damages::{distance, nearest_village};
use crate::state::AppState;

/// The longest kind slug taken.
const MAX_KIND_LEN: usize = 32;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Damaged {
    /// The object's network uuid.
    pub id: Uuid,
    pub kind: String,
    /// From its planet's centre, like a village's.
    pub position: Position,
    /// Its worst zone, 0..1.
    pub health: f64,
    /// The player whose blow took it under the threshold; read when the report is made only.
    #[serde(default)]
    pub culprit: Option<Uuid>,
    #[serde(default)]
    pub vehicle: bool,
    /// A vehicle somebody drives now: its repair waits.
    #[serde(default)]
    pub in_use: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Repaired {
    /// The object's network uuid.
    pub id: Uuid,
    /// Who repaired it; None: not a player (an admin, the object respawned).
    #[serde(default)]
    pub player_id: Option<Uuid>,
    /// Who held its mission, when not the repairer: owed a compensation.
    #[serde(default)]
    pub holder_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// The planet the objects stand on.
    pub scene: String,
    #[serde(default)]
    pub damages: Vec<Damaged>,
    #[serde(default)]
    pub repaired: Vec<Repaired>,
    /// Objects deleted from the world: their repair is called off.
    #[serde(default)]
    pub gone: Vec<Uuid>,
}

/// The game server's news of the damaged objects on a planet: repaired and gone first (an object
/// repaired then damaged again in the same call gets a new report), then the damaged ones, each given
/// to the nearest active village of a federation of that planet. Answers the reports open on it:
/// `{known, open: [{objectId, damageId, missionId}]}`.
pub async fn report(State(st): State<AppState>, Extension(caller): Extension<Caller>, Json(body): Json<Report>) -> Result<Json<Value>> {
    caller.require_role(ROLE_DELIVER)?;
    for r in &body.repaired {
        damages::close(&st.pool, r.id, "repaired", r.player_id, r.holder_id).await?;
    }
    for id in &body.gone {
        damages::close(&st.pool, *id, "gone", None, None).await?;
    }
    let mut known = 0;
    for fed in catalog::list_federations(&st.pool).await?.into_iter().filter(|f| f.planet_internal_name == body.scene) {
        let villages = world::active_villages(&st.pool, fed.id).await?;
        for d in &body.damages {
            let kind = d.kind.trim();
            if kind.is_empty() || kind.len() > MAX_KIND_LEN || !d.health.is_finite() {
                continue;
            }
            let at = [d.position.x, d.position.y, d.position.z];
            let Some((nearest, nearest_m)) = nearest_village(&villages, at) else { continue };
            // A report with a mission keeps the village that offers it; its distance follows the object.
            let open = damages::open_of(&st.pool, d.id).await?;
            let kept = open.filter(|o| o.mission_id.is_some()).and_then(|o| villages.iter().find(|v| v.id == o.village_id));
            let (village, distance_m) = match kept.and_then(|v| Some((v, distance(v, at)?))) {
                Some(v) => v,
                None => (nearest, nearest_m),
            };
            damages::upsert_open(&st.pool, &damages::Sighting {
                object: d.id,
                federation: fed.id,
                village: village.id,
                kind,
                vehicle: d.vehicle,
                position: at,
                distance_m,
                health: d.health.clamp(0.0, 1.0),
                culprit: d.culprit,
                in_use: d.in_use,
                idle_minutes: st.cfg.sim_damages_vehicle_idle_minutes,
            })
            .await?;
            known += 1;
        }
    }
    let open: Vec<Value> = damages::open_on(&st.pool, &body.scene)
        .await?
        .into_iter()
        .map(|(object, report, mission)| json!({ "objectId": object, "damageId": report, "missionId": mission }))
        .collect();
    Ok(Json(json!({ "known": known, "open": open })))
}
