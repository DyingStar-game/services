//! What the villages live through, whatever its kind (ADR 0027). A kind is a [`Source`]: it names itself and gives its
//! events; who shows them needs to know nothing more. A new kind is one more source in [`SOURCES`].

mod breakdowns;
mod convoys;
mod inspections;

use async_trait::async_trait;
use serde::Serialize;
use uuid::Uuid;

use crate::db::{catalog::Federation, population, world::{self, Village}};
use crate::error::Result;
use crate::state::AppState;

/// A text shown to people, in the languages of the game.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Text {
    pub en: &'static str,
    pub fr: &'static str,
}

/// What a kind is about. There are few of them, however many kinds: they are what one filters and colours by.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Security,
    People,
    Technical,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Kind {
    pub id: &'static str,
    pub family: Family,
    pub name: Text,
    /// Its events are known days ahead.
    pub foreseen: bool,
}

/// It happens at an hour of the village's own day, which only who knows its sun can tell.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct VillageHour {
    pub at: f64,
    /// Hours of that day.
    pub lasts: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub kind: &'static str,
    pub village_id: Uuid,
    /// Unix seconds; with a `village_hour`, a moment of the day it happens on.
    pub from: i64,
    /// None: until someone puts an end to it.
    pub to: Option<i64>,
    pub village_hour: Option<VillageHour>,
    /// What it bears on, when its kind does not say it all.
    pub subject: Option<Text>,
}

/// What sources are asked about: the villages, from now to some days ahead.
pub struct Span<'a> {
    pub st: &'a AppState,
    pub federation: &'a Federation,
    pub villages: Vec<Village>,
    seed: i64,
    layers: population::SettingLayers,
    /// Hours since the epoch.
    pub from_h: f64,
    pub to_h: f64,
}

impl Span<'_> {
    /// Draws the events of each village from its seed and its settings.
    fn draw(&self, of: impl Fn(&Village, i64, &crate::population::Settings) -> Vec<Event>) -> Vec<Event> {
        self.villages.iter().flat_map(|v| of(v, self.seed, &self.layers.for_village(v.id, v.village_type.as_deref()))).collect()
    }
}

#[async_trait]
pub trait Source: Sync {
    fn kind(&self) -> Kind;
    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>>;
}

/// Every kind there is.
pub const SOURCES: &[&dyn Source] = &[&inspections::Inspections, &convoys::Convoys, &breakdowns::Breakdowns];

/// The kinds, and their events from now to [days] ahead; of one village only when it is given.
#[derive(Debug, Serialize)]
pub struct Told {
    pub kinds: Vec<Kind>,
    pub events: Vec<Event>,
}

pub async fn tell(st: &AppState, federation: &Federation, village: Option<Uuid>, now: i64, days: i64) -> Result<Told> {
    let mut villages = world::active_villages(&st.pool, federation.id).await?;
    villages.retain(|v| village.is_none_or(|id| id == v.id));
    let from_h = now as f64 / 3600.0;
    let span = Span {
        st,
        federation,
        villages,
        seed: population::state(&st.pool).await?.seed,
        layers: population::load_settings(&st.pool).await?,
        from_h,
        to_h: from_h + (days * 24) as f64,
    };
    let mut events = vec![];
    for source in SOURCES {
        events.extend(source.events(&span).await?);
    }
    Ok(Told { kinds: SOURCES.iter().map(|s| s.kind()).collect(), events })
}

fn unix_s(hours: f64) -> i64 {
    (hours * 3600.0).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_own_name() {
        for (i, a) in SOURCES.iter().enumerate() {
            let a = a.kind();
            assert!(!a.name.en.is_empty() && !a.name.fr.is_empty(), "{}", a.id);
            assert!(SOURCES[i + 1..].iter().all(|b| b.kind().id != a.id), "{} twice", a.id);
        }
    }
}
