//! Tasks given by hand to one of the client's NPCs (the admin panel through the
//! cluster client's API, or its owner): walk somewhere, run one action of the
//! catalogue for a while, wait. The brain plays a task in place of what the NPC
//! was doing (`brain`), and goes back to its life after. Same kinds and
//! parameters as the service had before the clients played the NPCs.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::{self, Instant};
use tracing::{info, warn};

use super::store::{Store, Task};
use crate::{
    actions::{manual::focus, ActionContext, ActionRegistry},
    error::{NpcError, Result},
    horizon::messages::Vec3,
    npc::{spec::NpcSpec, state::NpcStatus},
};

/// Longest a task may hold the NPC, in seconds.
const MAX_S: u64 = 3600;
const POLL: Duration = Duration::from_millis(500);
/// Actions that cannot be run by hand (stubs, or the model's turn).
const NOT_MANUAL: [&str; 3] = ["check_vehicle_components", "go_sell_object", "llm_turn"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoToPosition {
    position: Vec3,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default = "default_hold")]
    hold_s: u64,
    #[serde(default = "default_timeout")]
    timeout_s: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunAction {
    action: String,
    #[serde(default)]
    config: Option<Value>,
    #[serde(default = "default_duration")]
    duration_s: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wait {
    seconds: u64,
}

fn default_hold() -> u64 {
    60
}
fn default_timeout() -> u64 {
    300
}
fn default_duration() -> u64 {
    300
}

fn bare_spec() -> NpcSpec {
    serde_json::from_value(json!({ "uuid": "" })).expect("bare spec")
}

/// Names of every action of the catalogue.
pub fn catalogue() -> Vec<&'static str> {
    ActionRegistry::catalogue(&bare_spec(), None).iter().map(|a| a.name()).collect()
}

/// Names of the actions that may be run by hand.
pub fn manual_actions() -> Vec<&'static str> {
    ActionRegistry::catalogue(&bare_spec(), None).iter().map(|a| a.name()).filter(|n| !NOT_MANUAL.contains(n)).collect()
}

/// What the task dialog offers: the kinds and their parameters, the actions,
/// and the config fields some actions take (`run_action.config`).
pub fn kinds() -> Value {
    json!({
        "kinds": [
            {
                "kind": "go_to_position",
                "params": {
                    "position": "{x, y, z} (required)",
                    "uuid": "object the position is local to (empty = the NPC's own frame)",
                    "hold_s": "seconds to stay once arrived (default 60)",
                    "timeout_s": "give up after (default 300)",
                },
            },
            {
                "kind": "run_action",
                "params": {
                    "action": "one of `actions` (required)",
                    "config": "overrides of that action's config block",
                    "duration_s": "focus on it for at most (default 300)",
                },
            },
            { "kind": "wait", "params": { "seconds": "1..3600 (required)" } },
        ],
        "actions": manual_actions(),
        "actionConfigs": {
            "drive_to_factory": { "destination": "string (e.g. F0003)", "max_speed_kmh": "number" },
            "take_a_walk": { "radius_m": "number", "pause_s": "integer", "max_distance_m": "number" },
        },
    })
}

/// Check a task before it is queued.
pub fn validate(kind: &str, params: &Value) -> Result<()> {
    let bad = |e: serde_json::Error| NpcError::BadRequest(format!("invalid {kind} params: {e}"));
    match kind {
        "go_to_position" => {
            let p: GoToPosition = serde_json::from_value(params.clone()).map_err(bad)?;
            if p.hold_s > MAX_S || p.timeout_s == 0 || p.timeout_s > MAX_S {
                return Err(NpcError::BadRequest(format!("hold_s and timeout_s must be within 0..{MAX_S}")));
            }
        }
        "run_action" => {
            let p: RunAction = serde_json::from_value(params.clone()).map_err(bad)?;
            if !manual_actions().contains(&p.action.as_str()) {
                return Err(NpcError::BadRequest(format!("unknown action '{}'", p.action)));
            }
            if p.duration_s == 0 || p.duration_s > MAX_S {
                return Err(NpcError::BadRequest(format!("duration_s must be within 1..{MAX_S}")));
            }
        }
        "wait" => {
            let p: Wait = serde_json::from_value(params.clone()).map_err(bad)?;
            if p.seconds == 0 || p.seconds > MAX_S {
                return Err(NpcError::BadRequest(format!("seconds must be within 1..{MAX_S}")));
            }
        }
        other => return Err(NpcError::BadRequest(format!("unknown task kind '{other}'"))),
    }
    Ok(())
}

/// What the NPC is doing, as its state says it: `manual:<action or kind>`.
pub fn label(task: &Task) -> String {
    match (task.kind.as_str(), task.params.get("action").and_then(Value::as_str)) {
        ("run_action", Some(a)) => format!("manual:{a}"),
        (kind, _) => format!("manual:{kind}"),
    }
}

/// Play `task` to its end and keep its outcome (unless it was cancelled).
pub async fn execute(task: Task, mut ctx: ActionContext, spec: NpcSpec, store: std::sync::Arc<Store>) {
    info!(task = task.id, kind = %task.kind, by = ?task.created_by, "manual task started");
    let result = match task.kind.as_str() {
        "go_to_position" => go_to_position(&mut ctx, &task.params).await,
        "run_action" => run_action(&mut ctx, &spec, &task.params).await,
        "wait" => wait(&task.params).await,
        other => Err(NpcError::BadRequest(format!("unknown task kind '{other}'"))),
    };
    let (status, error) = match &result {
        Ok(()) => ("done", None),
        Err(NpcError::Protocol(m)) if m.starts_with("timeout") => ("timeout", Some(m.clone())),
        Err(e) => ("failed", Some(e.to_string())),
    };
    match &error {
        None => info!(task = task.id, "manual task done"),
        Some(e) => warn!(task = task.id, status, error = %e, "manual task ended"),
    }
    if let Err(e) = store.finish_task(task.id, status, error.as_deref()).await {
        warn!(task = task.id, error = %e, "cannot keep the task's outcome");
    }
    // Its life plans again from scratch: it is no longer where it was.
    ctx.state.set_status(NpcStatus::Idle);
}

async fn go_to_position(ctx: &mut ActionContext, params: &Value) -> Result<()> {
    let p: GoToPosition = serde_json::from_value(params.clone())?;
    let uuid = p.uuid.unwrap_or_default();
    ctx.state.set_status(NpcStatus::Idle);
    // A stale arrival first, as the walks do.
    ctx.send.send("player", "client_action", json!({ "action": "npc_arrived_ack", "uuid": uuid })).await?;
    ctx.world.clear_arrived();
    ctx.send
        .send(
            "player",
            "client_action",
            json!({ "action": "npc_go_to_position", "uuid": uuid, "position": p.position }),
        )
        .await?;
    info!(frame = %uuid, position = ?p.position, "manual walk sent");
    let deadline = Instant::now() + Duration::from_secs(p.timeout_s);
    while !ctx.world.npc_arrived() {
        if Instant::now() >= deadline {
            return Err(NpcError::Protocol(format!("timeout: no arrival after {}s", p.timeout_s)));
        }
        time::sleep(POLL).await;
    }
    ctx.send.send("player", "client_action", json!({ "action": "npc_arrived_ack", "uuid": uuid })).await?;
    ctx.world.clear_arrived();
    info!(hold_s = p.hold_s, "manual walk arrived");
    time::sleep(Duration::from_secs(p.hold_s)).await;
    Ok(())
}

async fn run_action(ctx: &mut ActionContext, spec: &NpcSpec, params: &Value) -> Result<()> {
    let p: RunAction = serde_json::from_value(params.clone())?;
    let mut spec = spec.clone();
    if let Some(cfg) = p.config {
        let mut v = serde_json::to_value(&spec)?;
        v[&p.action] = cfg;
        spec = serde_json::from_value(v)
            .map_err(|e| NpcError::BadRequest(format!("invalid config for {}: {e}", p.action)))?;
    }
    focus(ctx, &spec, &p.action, Duration::from_secs(p.duration_s)).await
}

async fn wait(params: &Value) -> Result<()> {
    let p: Wait = serde_json::from_value(params.clone())?;
    time::sleep(Duration::from_secs(p.seconds)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_params() {
        assert!(validate("wait", &json!({ "seconds": 10 })).is_ok());
        assert!(validate("wait", &json!({ "seconds": 0 })).is_err());
        assert!(validate("wait", &json!({ "seconds": 10, "x": 1 })).is_err());
        assert!(validate("go_to_position", &json!({ "position": { "x": 1.0, "y": 2.0, "z": 3.0 } })).is_ok());
        assert!(validate("go_to_position", &json!({ "position": { "x": 1.0, "y": 2.0, "z": 3.0 }, "timeout_s": 0 }))
            .is_err());
        assert!(validate("run_action", &json!({ "action": "go_home" })).is_ok());
        assert!(validate("run_action", &json!({ "action": "llm_turn" })).is_err());
        assert!(validate("fly", &json!({})).is_err());
    }

    #[test]
    fn labels_say_the_action() {
        let t = |kind: &str, params: Value| Task {
            id: 1,
            npc_id: uuid::Uuid::nil(),
            kind: kind.into(),
            params,
            force_online: false,
            status: "running".into(),
            error: None,
            created_by: None,
            created_at: ::time::OffsetDateTime::UNIX_EPOCH,
            started_at: None,
            finished_at: None,
        };
        assert_eq!(label(&t("run_action", json!({ "action": "go_home" }))), "manual:go_home");
        assert_eq!(label(&t("wait", json!({ "seconds": 3 }))), "manual:wait");
    }
}
