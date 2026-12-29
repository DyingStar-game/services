//! Events people plan (ADR 0028): the same as those that come by themselves, at a moment of their choice.

use time::OffsetDateTime;
use tracing::info;
use uuid::Uuid;

use super::{span, unix_s, Event, Kind, Source, SOURCES};
use crate::auth::Caller;
use crate::db::{catalog::Federation, planned, world};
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

/// Plans one in a village; as soon as it may be when no moment is given.
pub async fn plan(st: &AppState, fed: &Federation, by: &Caller, village: Uuid, kind: &str, from: Option<i64>, now: i64) -> Result<Event> {
    let (source, kind) = source(kind)?;
    let plan = kind.plan.ok_or_else(|| AppError::BadRequest(format!("a {} is not planned", kind.id)))?;
    by.require(plan.right)?;
    let soonest = now + unix_s(plan.ahead_h);
    let from = from.map_or(soonest, |f| if f >= soonest - GRACE_S { f.max(soonest) } else { f });
    if !(soonest..=now + FARTHEST_DAYS * 86_400).contains(&from) {
        return Err(AppError::BadRequest(format!("a {} is planned from {soonest} on, {FARTHEST_DAYS} days ahead at most", kind.id)));
    }
    let at = OffsetDateTime::from_unix_timestamp(from).map_err(|_| AppError::BadRequest("from is not a moment".into()))?;
    let here = world::active_villages(&st.pool, fed.id).await?.into_iter().find(|v| v.id == village).ok_or_else(|| AppError::NotFound(format!("village {village}")))?;

    let mut tx = st.pool.begin().await?;
    planned::lock(&mut tx, village).await?;
    if let Some(why) = source.refusal(st, &here).await? {
        return Err(AppError::conflict("EVENT_IMPOSSIBLE", why));
    }
    let from_h = from as f64 / 3600.0;
    let around = span(st, fed, Some(village), from_h - plan.apart_h, from_h + plan.apart_h).await?;
    if source.events(&around).await?.iter().any(|e| !free_of(from, e, unix_s(plan.apart_h))) {
        return Err(AppError::conflict("EVENT_TOO_CLOSE", format!("another {} is too close", kind.id)));
    }
    let made = planned::insert(&mut tx, village, kind.id, at, &by.label()).await?;
    tx.commit().await?;
    info!(event = %made.id, kind = kind.id, village = %here.code, by = %by.label(), %at, "event planned");
    let around = span(st, fed, Some(village), from_h, from_h).await?;
    source.events(&around).await?.into_iter().find(|e| e.planned == Some(made.id)).ok_or_else(|| AppError::NotFound(format!("event {}", made.id)))
}

/// Calls off what has not come yet.
pub async fn cancel(st: &AppState, by: &Caller, id: Uuid) -> Result<()> {
    let event = planned::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("event {id}")))?;
    if let Some(plan) = source(&event.kind)?.1.plan {
        by.require(plan.right)?;
    }
    if !planned::cancel(&st.pool, id, &by.label()).await? {
        return Err(AppError::conflict("EVENT_BEGUN", "it has begun"));
    }
    info!(event = %id, by = %by.label(), "event called off");
    Ok(())
}
