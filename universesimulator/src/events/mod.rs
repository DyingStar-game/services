//! What the villages live through, whatever its kind (ADR 0027), and what people plan for them (`plan`, ADR 0028). A kind is a [`Source`]: it names itself and gives its
//! events; who shows them needs to know nothing more. A new kind is one more source in [`SOURCES`].

pub mod begin;
pub mod breakdowns;
pub mod convoys;
pub mod dust_walls;
pub mod inspections;
pub mod plan;
pub mod scenarios;
mod shortages;

use async_trait::async_trait;
use serde::Serialize;
use uuid::Uuid;

use crate::db::{catalog::Federation, planned::{self, PlannedEvent}, population, world::{self, Village}};
use crate::error::Result;
use crate::population::Settings;
use crate::state::AppState;

/// A text shown to people, in the languages of the game.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Text {
    pub en: &'static str,
    pub fr: &'static str,
}

/// The same, when what it names is in the database.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Subject {
    pub en: String,
    pub fr: String,
}

/// What a kind is about. There are few of them, however many kinds: they are what one filters and colours by.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Nature,
    Security,
    People,
    Technical,
}

#[derive(Debug, Clone, Copy)]
pub struct Kind {
    pub id: &'static str,
    pub family: Family,
    pub name: Text,
    /// Its events are known days ahead.
    pub foreseen: bool,
    /// How people may plan one; None: they may not.
    pub plan: Option<Plan>,
}

/// How an event of a kind is planned.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    /// Hours it is told to the game before it comes: no sooner than that.
    pub ahead_h: f64,
    /// Hours between two of them in a village.
    pub apart_h: f64,
    /// The hour of the village's day it comes at, when it has one.
    pub village_hour: Option<f64>,
    /// What it does, told before it is planned.
    pub effect: Text,
    /// Whether one under way may be called off: only when calling it off puts back all it changed.
    pub stoppable: bool,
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
    pub subject: Option<Subject>,
    /// The plan it comes from, when people wanted it; None: drawn, or it just happened.
    pub planned: Option<Uuid>,
    /// What it was planned together with.
    pub run: Option<Run>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub id: Uuid,
    pub name: String,
}

impl Event {
    /// One that people planned, which goes on until someone puts an end to it.
    fn planned(kind: &'static str, p: &PlannedEvent) -> Self {
        Self {
            id: p.id.to_string(),
            kind,
            village_id: p.village_id,
            from: p.starts_at.unix_timestamp(),
            to: None,
            village_hour: None,
            subject: None,
            planned: Some(p.id),
            run: p.run_id.zip(p.run_name.clone()).map(|(id, name)| Run { id, name }),
        }
    }
}

/// What sources are asked about: the villages, from now to some days ahead.
pub struct Span<'a> {
    pub st: &'a AppState,
    pub federation: &'a Federation,
    pub villages: Vec<Village>,
    seed: i64,
    layers: population::SettingLayers,
    planned: Vec<PlannedEvent>,
    /// Hours since the epoch.
    pub from_h: f64,
    pub to_h: f64,
}

impl Span<'_> {
    /// Draws the events of each village from its seed and its settings.
    fn draw(&self, of: impl Fn(&Village, i64, &Settings) -> Vec<Event>) -> Vec<Event> {
        self.villages.iter().flat_map(|v| of(v, self.seed, &self.layers.for_village(v.id, v.village_type.as_deref()))).collect()
    }

    /// What people planned of a kind, from [before_h] hours before the span to its end.
    fn planned<'s>(&'s self, kind: &'s str, before_h: f64) -> impl Iterator<Item = (&'s PlannedEvent, Settings)> + 's {
        let (from, to) = (unix_s(self.from_h - before_h), unix_s(self.to_h));
        self.planned
            .iter()
            .filter(move |p| p.kind == kind && (from..=to).contains(&p.starts_at.unix_timestamp()))
            .filter_map(|p| self.villages.iter().find(|v| v.id == p.village_id).map(|v| (p, self.layers.for_village(v.id, v.village_type.as_deref()))))
    }
}

#[async_trait]
pub trait Source: Sync {
    fn kind(&self) -> Kind;
    /// One that people planned, with what its kind adds to it.
    fn told(&self, planned: &PlannedEvent, settings: &Settings) -> Event;
    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>>;
    /// Why a village cannot have one, whatever the moment.
    async fn refusal(&self, _st: &AppState, _fed: &Federation, _village: &Village) -> Result<Option<&'static str>> {
        Ok(None)
    }
    /// How long before its moment (hours) a planned one is begun by us; None: the game reads it, and does the rest.
    fn begins_ahead_h(&self) -> Option<f64> {
        None
    }
    /// Has it happen.
    async fn begin(&self, _st: &AppState, _fed: &Federation, _village: &Village, _event: &PlannedEvent, _now: i64) -> Result<()> {
        Ok(())
    }
}

/// Every kind there is.
pub const SOURCES: &[&dyn Source] = &[&dust_walls::DustWalls, &inspections::Inspections, &convoys::Convoys, &breakdowns::Breakdowns, &shortages::Shortages];

/// How far back a planned event may have begun and still go on.
const LONGEST_H: f64 = 24.0 * 31.0;

/// The villages of a federation, or one of them, over some hours.
async fn span<'a>(st: &'a AppState, federation: &'a Federation, village: Option<Uuid>, from_h: f64, to_h: f64) -> Result<Span<'a>> {
    let mut villages = world::active_villages(&st.pool, federation.id).await?;
    villages.retain(|v| village.is_none_or(|id| id == v.id));
    let since = time::OffsetDateTime::from_unix_timestamp(unix_s(from_h - LONGEST_H)).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    Ok(Span {
        st,
        federation,
        villages,
        seed: population::state(&st.pool).await?.seed,
        layers: population::load_settings(&st.pool).await?,
        planned: planned::since(&st.pool, federation.id, since).await?,
        from_h,
        to_h,
    })
}

/// All that happens to them from now to [days] ahead; to one village only when it is given.
pub async fn tell(st: &AppState, federation: &Federation, village: Option<Uuid>, now: i64, days: i64) -> Result<Vec<Event>> {
    let from_h = now as f64 / 3600.0;
    let span = span(st, federation, village, from_h, from_h + (days * 24) as f64).await?;
    let mut events = vec![];
    for source in SOURCES {
        events.extend(source.events(&span).await?);
    }
    Ok(events)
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
            assert!(a.plan.is_none_or(|p| !p.effect.en.is_empty() && !p.effect.fr.is_empty() && p.ahead_h >= 0.0), "{}", a.id);
            assert!(SOURCES[i + 1..].iter().all(|b| b.kind().id != a.id), "{} twice", a.id);
        }
    }
}
