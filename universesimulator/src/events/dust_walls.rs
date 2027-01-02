//! A wall of dust runs over the village. It is an object of the game (`forced_dust_wall.gd`), made upwind three minutes
//! before it arrives: its drawing, its wind, its dust and the village's alarm follow from it there.

use std::sync::LazyLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{Event, Family, Kind, Plan, Source, Span, Text};
use crate::clients::PoiItem;
use crate::db::{catalog::Federation, planned::PlannedEvent, world::Village};
use crate::error::{AppError, Result};
use crate::population::Settings;
use crate::state::AppState;

pub struct DustWalls;
pub const ID: &str = "dust_wall";

/// The numbers of the game, brought by the panel's `scripts/dust-wall.mjs`, which refuses a game that works them out
/// another way than below.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shape {
    scene: String,
    r#type: String,
    lead_s: f64,
    speed: f64,
    length: f64,
    height: f64,
    passed_margin_s: f64,
    calm: f64,
    rise_s: f64,
    depth: f64,
    spread: f64,
    tail_depths: f64,
    wander: [f64; 2],
}

static SHAPE: LazyLock<Shape> = LazyLock::new(|| serde_json::from_str(include_str!("dust_wall.json")).expect("dust_wall.json"));

impl Shape {
    /// How far the front as drawn leads the line it runs on, in depths (`front_lead_m(0, 1, 1)`).
    fn lead_share(&self) -> f64 {
        self.wander[0] * (0.6 * 1.3f64.sin() + 0.4 * 4.1f64.sin()) + self.wander[1] * 0.7f64.sin()
    }

    /// When its tail has left the village, seconds after it was made (`passed_after_s`).
    fn passed_s(&self) -> f64 {
        let grows = self.lead_share() * self.spread;
        (self.lead_s * (1.0 + grows) + self.tail_depths * self.depth / self.speed) / (1.0 + grows - self.tail_depths * self.spread)
    }

    fn lasts_s(&self) -> f64 {
        self.passed_s() + self.passed_margin_s
    }
}

/// A place of a body, in its frame.
pub type At = [f64; 3];

fn of_village(village: &Village) -> Option<At> {
    Some([village.x?, village.y?, village.z?])
}

/// Latitude and longitude as the game counts them, and the distance to the centre of the body.
fn place([x, y, z]: At) -> Option<(f64, f64, f64)> {
    let radius = (x * x + y * y + z * z).sqrt();
    (radius > 0.0).then(|| ((y / radius).asin().to_degrees(), -z.atan2(x).to_degrees(), radius))
}

/// The object the game makes when an admin calls a wall (`ForcedDustWall.spawn_data`), [now] in unix seconds.
fn wall(at: At, body: Uuid, wind: [f64; 2], now: f64) -> Option<PoiItem> {
    let s = &*SHAPE;
    let (lat, lon, radius) = place(at)?;
    let force = wind[0].hypot(wind[1]);
    let [east, north] = if force < s.calm { [0.0, 1.0] } else { wind.map(|w| w / force) };
    let away = s.speed * s.lead_s + s.lead_share() * (s.depth + s.spread * s.speed * s.lead_s);
    let wide = radius * lat.to_radians().cos().max(0.01);
    Some(PoiItem {
        uuid: Uuid::new_v4(),
        object_type: s.r#type.clone(),
        data: json!({
            "scenename": s.scene,
            "parent_id": body,
            "position": { "x": at[0], "y": at[1], "z": at[2] },
            "rotation": { "x": 0, "y": 0, "z": 0 },
            "origin_lon": lon - (east * away / wide).to_degrees(),
            "origin_lat": lat - (north * away / radius).to_degrees(),
            "east": east,
            "north": north,
            "speed_m_s": s.speed,
            "length_m": s.length,
            "height_m": s.height,
            "born_at": now,
            "dies_at": now + s.lasts_s(),
            // Born risen, and as thick as they come.
            "age0": s.rise_s,
            "clear": 1,
        }),
    })
}

/// The wind over a place and the body it is on; None where there is no air, or no place.
async fn wind(st: &AppState, fed: &Federation, at: At) -> Result<Option<(Uuid, [f64; 2])>> {
    let Some((lat, lon, _)) = place(at) else { return Ok(None) };
    let Some(body) = st.clients.persistence.find_planet(&fed.planet_internal_name).await? else { return Ok(None) };
    Ok(st.clients.weather.wind(body, lat, lon).await?.map(|wind| (body, wind)))
}

#[async_trait]
impl Source for DustWalls {
    fn kind(&self) -> Kind {
        Kind {
            id: ID,
            family: Family::Nature,
            name: Text { en: "Dust wall", fr: "Mur de poussi\u{e8}re" },
            foreseen: false,
            plan: Some(Plan {
                ahead_h: SHAPE.lead_s / 3600.0,
                apart_h: 0.5,
                village_hour: None,
                stoppable: false,
                effect: Text {
                    en: "A wall of dust 20 km wide and 1.5 km high runs over the village. Its alarm sounds and every player there sees it. It is over about 13 minutes later.",
                    fr: "Un mur de poussi\u{e8}re de 20 km de large et 1,5 km de haut passe sur le village. L'alarme sonne et tous les joueurs sur place le voient. C'est fini environ 13 minutes plus tard.",
                },
            }),
        }
    }

    fn told(&self, planned: &PlannedEvent, _: &Settings) -> Event {
        let over = (SHAPE.lasts_s() - SHAPE.lead_s).round() as i64;
        Event { to: Some(planned.starts_at.unix_timestamp() + over), ..Event::planned(ID, planned) }
    }

    /// Those not made yet; once made it is the game's, and told with its weather.
    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        Ok(span
            .planned(ID, super::LONGEST_H)
            .filter(|(p, _)| p.begun_at.is_none())
            .map(|(p, settings)| self.told(p, &settings))
            .collect())
    }

    async fn refusal(&self, st: &AppState, fed: &Federation, village: &Village) -> Result<Option<&'static str>> {
        let blows = match of_village(village) {
            Some(at) => wind(st, fed, at).await?.is_some(),
            None => false,
        };
        Ok((!blows).then_some("no air carries dust there"))
    }

    fn begins_ahead_h(&self) -> Option<f64> {
        Some(SHAPE.lead_s / 3600.0)
    }

    async fn begin(&self, st: &AppState, fed: &Federation, village: &Village, _: &PlannedEvent, now: i64) -> Result<()> {
        match of_village(village) {
            Some(at) => call(st, fed, at, now).await,
            None => Err(no_air()),
        }
    }
}

fn no_air() -> AppError {
    AppError::conflict("EVENT_IMPOSSIBLE", "no air carries dust there")
}

/// Makes a wall that runs over [at] a few minutes from now.
pub async fn call(st: &AppState, fed: &Federation, at: At, now: i64) -> Result<()> {
    let blown = wind(st, fed, at).await?;
    let made = blown.and_then(|(body, wind)| wall(at, body, wind, now as f64)).ok_or_else(no_air)?;
    st.clients.persistence.create_item(&made).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_starts_upwind_and_leaves_after_its_tail() {
        let r = 6_000_000.0;
        // On the equator, at the game's longitude 90.
        let at = [0.0, 0.0, -r];
        let made = wall(at, Uuid::nil(), [3.0, 0.0], 1000.0).unwrap().data;
        let n = |key: &str| made[key].as_f64().unwrap();
        assert_eq!((n("east"), n("north"), n("origin_lat")), (1.0, 0.0, 0.0));
        let metres = (90.0 - n("origin_lon")).to_radians() * r;
        assert!((2700.0..3900.0).contains(&metres), "{metres} m to the west");
        assert!((900.0..1200.0).contains(&(n("dies_at") - n("born_at"))));
        assert_eq!(wall(at, Uuid::nil(), [0.2, 0.0], 0.0).unwrap().data["north"], 1.0, "in a calm, from the south");
    }
}
