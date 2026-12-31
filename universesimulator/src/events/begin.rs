//! Has the planned events that are ours to begin happen, at their moment (ADR 0029). Apart from the tick, which is
//! minutes long and may be paused: people chose these.

use std::time::Duration;

use time::OffsetDateTime;
use tracing::{info, warn};

use super::{unix_s, SOURCES};
use crate::db::{catalog, planned, world};
use crate::error::Result;
use crate::state::AppState;

const EVERY: Duration = Duration::from_secs(10);
/// One that still cannot begin so long after its moment is given up (seconds).
const GIVEN_UP_S: i64 = 1800;

pub async fn run_loop(st: AppState) {
    let mut interval = tokio::time::interval(EVERY);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if let Err(e) = begin_due(&st, OffsetDateTime::now_utc().unix_timestamp()).await {
            warn!(error = %e, "planned events not begun");
        }
    }
}

/// Begins all that is due; returns how many did.
pub async fn begin_due(st: &AppState, now: i64) -> Result<usize> {
    let mut begun = 0;
    for source in SOURCES {
        let Some(ahead_h) = source.begins_ahead_h() else { continue };
        let by = OffsetDateTime::from_unix_timestamp(now + unix_s(ahead_h)).unwrap_or(OffsetDateTime::UNIX_EPOCH);
        for event in planned::due(&st.pool, source.kind().id, by).await? {
            let Some(village) = world::get_village(&st.pool, event.village_id).await? else { continue };
            let Some(fed) = catalog::get_federation(&st.pool, village.federation_id).await? else { continue };
            if !planned::claim(&st.pool, event.id).await? {
                continue;
            }
            match source.begin(st, &fed, &village, &event, now).await {
                Ok(()) => {
                    begun += 1;
                    info!(event = %event.id, kind = %event.kind, village = %village.code, "planned event begun");
                }
                Err(e) if now - event.starts_at.unix_timestamp() < GIVEN_UP_S => {
                    planned::release(&st.pool, event.id).await?;
                    warn!(event = %event.id, kind = %event.kind, error = %e, "planned event not begun, tried again");
                }
                Err(e) => warn!(event = %event.id, kind = %event.kind, error = %e, "planned event given up"),
            }
        }
    }
    Ok(begun)
}
