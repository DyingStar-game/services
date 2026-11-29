//! An action of the catalogue run on its own for a while: a mind's `action:`
//! step (`mind::exec`).

use std::time::Duration;

use tokio::time::{self, Instant};
use tracing::info;

use super::{ActionContext, ActionRegistry};
use crate::{
    error::{NpcError, Result},
    npc::spec::NpcSpec,
};

const POLL: Duration = Duration::from_millis(500);
/// A focused action that has not been eligible for this long after running
/// is done (longer than a walk's arrival watchdog, so a walk is not cut short).
const IDLE_DONE: Duration = Duration::from_secs(150);

/// Run one of the catalogue's actions for at most `duration`, as often as it is
/// eligible, until it has had nothing to do for a while (a mind's `action:`
/// step).
pub async fn focus(ctx: &mut ActionContext, spec: &NpcSpec, name: &str, duration: Duration) -> Result<()> {
    let action = ActionRegistry::catalogue(spec, None)
        .into_iter()
        .find(|a| a.name() == name)
        .ok_or_else(|| NpcError::BadRequest(format!("unknown action '{name}'")))?;
    // No schedule gating while focused.
    ctx.allowed_actions = None;

    let deadline = Instant::now() + duration;
    let mut runs = 0u32;
    let mut last_active = Instant::now();
    while Instant::now() < deadline {
        if action.can_run(ctx) {
            let left = deadline.saturating_duration_since(Instant::now());
            match time::timeout(left, action.run(ctx)).await {
                Ok(r) => r?,
                Err(_) => break,
            }
            runs += 1;
            last_active = Instant::now();
        } else if runs > 0 && last_active.elapsed() >= IDLE_DONE {
            break;
        }
        time::sleep(POLL).await;
    }
    if runs == 0 {
        return Err(NpcError::Protocol(format!(
            "timeout: '{name}' never became eligible in {}s",
            duration.as_secs()
        )));
    }
    info!(npc = %ctx.npc_name, action = %name, runs, "focused action over");
    Ok(())
}

