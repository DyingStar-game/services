//! Events people plan (ADR 0028): the same as those that come by themselves, at a moment of their choice.

use serde::Deserialize;
use time::OffsetDateTime;
use tracing::info;
use uuid::Uuid;

use super::{span, unix_s, Event, Kind, Plan, Source, SOURCES};
use crate::auth::Caller;
use crate::db::{catalog::Federation, planned::{self, PlannedEvent}, population, world};
use crate::error::{AppError, Result};
use crate::state::AppState;

/// The farthest one may plan (days): beyond, nothing is foreseen.
pub const FARTHEST_DAYS: i64 = 30;
/// Who asks for the soonest is not refused for the time their request took.
const GRACE_S: i64 = 60;

fn source(kind: &str) -> Result<(&'static dyn Source, Kind)> {
    SOURCES.iter().map(|s| (*s, s.kind())).find(|(_, k)| k.id == kind).ok_or_else(|| AppError::BadRequest(format!("no event is a {kind}")))
}

/// Whether [from] is free of [other]: an event has the time of its kind before and after it; one that waits for
/// someone leaves no room for another.
fn free_of(from: i64, other: &Event, apart_s: i64) -> bool {
    other.to.is_some_and(|to| from >= to.max(other.from) + apart_s) || from + apart_s <= other.from && other.to.is_some()
}

/// One event wanted.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub kind: String,
    /// Unix seconds; as soon as it may be when absent. Of a kind that comes at an hour of the village's day, the moment
    /// that hour comes.
    pub from: Option<i64>,
}

/// How a kind is planned, when the caller may.
pub fn allowed(by: &Caller, kind: &str) -> Result<(&'static dyn Source, Kind, Plan)> {
    by.require_narration()?;
    let (source, kind) = source(kind)?;
    let plan = kind.plan.ok_or_else(|| AppError::BadRequest(format!("a {} is not planned", kind.id)))?;
    Ok((source, kind, plan))
}

/// Plans events in a village: all of them, or none. [name]: what they are together, if anything.
pub async fn plan(st: &AppState, fed: &Federation, by: &Caller, village: Uuid, name: Option<&str>, wanted: &[Wanted], now: i64) -> Result<Vec<Event>> {
    let here = world::active_villages(&st.pool, fed.id).await?.into_iter().find(|v| v.id == village).ok_or_else(|| AppError::NotFound(format!("village {village}")))?;
    let settings = population::load_settings(&st.pool).await?.for_village(here.id, here.village_type.as_deref());
    let mut steps = vec![];
    for w in wanted {
        let (source, kind, plan) = allowed(by, &w.kind)?;
        let soonest = now + unix_s(plan.ahead_h);
        let from = w.from.map_or(soonest, |f| if f >= soonest - GRACE_S { f.max(soonest) } else { f });
        if !(soonest..=now + FARTHEST_DAYS * 86_400).contains(&from) {
            return Err(AppError::BadRequest(format!("a {} is planned from {soonest} on, {FARTHEST_DAYS} days ahead at most", kind.id)));
        }
        let at = OffsetDateTime::from_unix_timestamp(from).map_err(|_| AppError::BadRequest("from is not a moment".into()))?;
        if let Some(why) = source.refusal(st, fed, &here).await? {
            return Err(AppError::conflict("EVENT_IMPOSSIBLE", why));
        }
        steps.push((source, kind, plan, at));
    }

    let mut tx = st.pool.begin().await?;
    planned::lock(&mut tx, village).await?;
    let run = match name {
        Some(name) => Some(planned::insert_run(&mut tx, name, &by.label()).await?),
        None => None,
    };
    let mut made: Vec<Event> = vec![];
    for (source, kind, plan, at) in steps {
        let from = at.unix_timestamp();
        let from_h = from as f64 / 3600.0;
        let around = span(st, fed, Some(village), from_h - plan.apart_h, from_h + plan.apart_h).await?;
        let others = source.events(&around).await?;
        // One that began may be told by someone else since: a wall of dust is the game's.
        let just_begun = around.planned(kind.id, plan.apart_h).any(|(p, _)| p.begun_at.is_some() && (from - p.starts_at.unix_timestamp()).abs() < unix_s(plan.apart_h));
        if just_begun || others.iter().chain(made.iter().filter(|e| e.kind == kind.id)).any(|e| !free_of(from, e, unix_s(plan.apart_h))) {
            return Err(AppError::conflict("EVENT_TOO_CLOSE", format!("another {} is too close", kind.id)));
        }
        let mut event = PlannedEvent { id: Uuid::nil(), village_id: village, kind: kind.id.into(), starts_at: at, begun_at: None, run_id: run, run_name: name.map(str::to_string), resource_id: None, over_at: None };
        event.id = planned::insert(&mut tx, &event, &by.label()).await?;
        made.push(source.told(&event, &settings));
    }
    tx.commit().await?;
    for e in &made {
        info!(event = %e.id, kind = e.kind, village = %here.code, by = %by.label(), from = e.from, run = name, "event planned");
    }
    Ok(made)
}

/// Calls off what has not begun of these, and what is under way of a kind that may be stopped.
async fn cancel(st: &AppState, by: &Caller, events: &[PlannedEvent]) -> Result<()> {
    by.require_narration()?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let mut ids = Vec::new();
    for event in events {
        if event.starts_at.unix_timestamp() > now || under_way(st, event, now).await? {
            ids.push(event.id);
        }
    }
    let gone = planned::cancel(&st.pool, &ids, &by.label()).await?;
    if gone == 0 {
        return Err(AppError::conflict("EVENT_BEGUN", "nothing is left to call off"));
    }
    info!(events = ?ids, gone, by = %by.label(), "events called off");
    Ok(())
}

/// Whether one that has come still goes on and may be stopped.
async fn under_way(st: &AppState, event: &PlannedEvent, now: i64) -> Result<bool> {
    let Some(source) = SOURCES.iter().find(|s| {
        let kind = s.kind();
        kind.id == event.kind && kind.plan.is_some_and(|p| p.stoppable)
    }) else {
        return Ok(false);
    };
    let Some(village) = world::get_village(&st.pool, event.village_id).await? else { return Ok(false) };
    let settings = population::load_settings(&st.pool).await?.for_village(village.id, village.village_type.as_deref());
    Ok(source.told(event, &settings).to > Some(now))
}

pub async fn cancel_event(st: &AppState, by: &Caller, id: Uuid) -> Result<()> {
    let event = planned::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("event {id}")))?;
    cancel(st, by, &[event]).await
}

pub async fn cancel_run(st: &AppState, by: &Caller, run: Uuid) -> Result<()> {
    let events = planned::of_run(&st.pool, run).await?;
    if events.is_empty() {
        return Err(AppError::NotFound(format!("run {run}")));
    }
    cancel(st, by, &events).await
}
