//! The scenarios (ADR 0029): written once, played in any village. When each step comes is worked out by who plays one,
//! who knows the sun of the village; [`super::plan`] checks it.

use uuid::Uuid;

use super::plan;
use crate::auth::Caller;
use crate::db::scenarios::{self as db, Scenario, Step};
use crate::error::{AppError, Result};
use crate::state::AppState;

pub const MOST_STEPS: usize = 12;
const LONGEST_NAME: usize = 80;

/// The name as it is kept, once all is as it should be: one writes only with what one may plan.
fn checked<'a>(by: &Caller, name: &'a str, steps: &[Step]) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST_NAME {
        return Err(AppError::BadRequest(format!("a name has 1 to {LONGEST_NAME} characters")));
    }
    if steps.is_empty() || steps.len() > MOST_STEPS {
        return Err(AppError::BadRequest(format!("a scenario has 1 to {MOST_STEPS} steps")));
    }
    let farthest = plan::FARTHEST_DAYS * 86_400;
    if steps.iter().any(|s| !(0..=farthest).contains(&s.after)) || steps.iter().map(|s| s.after).sum::<i64>() > farthest {
        return Err(AppError::BadRequest(format!("a scenario lasts {} days at most", plan::FARTHEST_DAYS)));
    }
    may(by, steps)?;
    Ok(name)
}

fn may(by: &Caller, steps: &[Step]) -> Result<()> {
    steps.iter().try_for_each(|s| plan::allowed(by, &s.kind).map(|_| ()))
}

/// The one with that id, when the caller may change it.
async fn theirs(st: &AppState, by: &Caller, id: Uuid) -> Result<Scenario> {
    let scenario = db::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("scenario {id}")))?;
    may(by, &scenario.steps)?;
    Ok(scenario)
}

pub async fn create(st: &AppState, by: &Caller, name: &str, steps: &[Step]) -> Result<Scenario> {
    db::put(&st.pool, Uuid::new_v4(), checked(by, name, steps)?, steps, &by.label()).await
}

pub async fn change(st: &AppState, by: &Caller, id: Uuid, name: &str, steps: &[Step]) -> Result<Scenario> {
    theirs(st, by, id).await?;
    db::put(&st.pool, id, checked(by, name, steps)?, steps, &by.label()).await
}

/// What it already had happen stays.
pub async fn delete(st: &AppState, by: &Caller, id: Uuid) -> Result<()> {
    theirs(st, by, id).await?;
    db::delete(&st.pool, id).await
}
