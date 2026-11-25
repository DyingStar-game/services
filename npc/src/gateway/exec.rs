//! Executes movement orders (`NPC_GATEWAY.md` §6.2, §7). The runtime aborts
//! whatever holds the action slot and gives it to [`run`]: nothing pre-empts
//! it, which makes it the `Override` layer above `Goal`.
//!
//! No path is computed here: the destination is handed to Godot, whose navmesh
//! walks the NPC there.

use std::time::Duration;

use serde_json::json;
use tokio::time::{self, Instant};
use tracing::info;

use super::{
    order::{self, MAX_HOLD_S, Order, OrderError, OrderKind, WorldCheck},
    slot::MoveOutcome,
};
use crate::{
    actions::{
        ActionContext,
        drive_to_factory::brake_truck,
        follow_player::{FOLLOW_HALTED_KEY, FOLLOW_TARGET_KEY},
        vehicle_access,
    },
    error::{NpcError, Result},
    horizon::messages::Vec3,
    llm::perception::{Place, known_places},
    npc::{spec::NpcSpec, state::{NpcState, NpcStatus}},
    world::view::WorldView,
    world_data::WorldData,
};

const WALK_TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(250);
const DEFAULT_HOLD_S: u64 = 60;
/// A position local to an object stays near it.
const MAX_LOCAL_M: f64 = 10_000.0;
/// Without world data the planet's radius is unknown; accept any planet-sized value.
const MAX_ROOT_M: f64 = 1.0e8;

/// The live world an order is checked against.
pub struct Live<'a> {
    pub world: &'a WorldView,
    pub places: Vec<Place>,
}

impl<'a> Live<'a> {
    pub fn new(spec: &NpcSpec, state: &NpcState, world: &'a WorldView) -> Self {
        let wd = WorldData::shared();
        Self { world, places: known_places(spec, state, world, wd.as_deref()) }
    }
}

impl WorldCheck for Live<'_> {
    fn place_known(&self, id: &str) -> bool {
        self.places.iter().any(|p| p.id == id)
    }

    fn in_bounds(&self, p: &Vec3, frame: Option<&str>) -> bool {
        let len = (p.x * p.x + p.y * p.y + p.z * p.z).sqrt();
        let Some(f) = frame.filter(|f| !f.is_empty()) else {
            return len <= root_limit();
        };
        match self.world.objects.get(f) {
            Some(o) if o.object_type != "planet" => len <= MAX_LOCAL_M,
            Some(_) => len <= root_limit(),
            // The planet itself is often only known as our parent.
            None => self.world.my_parent().as_deref() == Some(f) && len <= root_limit(),
        }
    }
}

fn root_limit() -> f64 {
    WorldData::shared().map(|w| w.radius_m() * 2.0).unwrap_or(MAX_ROOT_M)
}

/// Where `kind` sends the NPC: `(frame, position)`, or why it cannot go.
/// `Ok(None)` for a stop.
pub fn resolve(
    kind: &OrderKind,
    spec: &NpcSpec,
    state: &NpcState,
    world: &WorldView,
) -> std::result::Result<Option<(String, Vec3)>, String> {
    let live = Live::new(spec, state, world);
    let order = Order {
        order_id: String::new(),
        kind: kind.clone(),
        moderator: String::new(),
        reason: None,
        expires_at: None,
    };
    order::validate(&order, super::Role::Admin, &live).map_err(|e| match e {
        OrderError::UnknownPlace(p) => format!("unknown place '{p}'"),
        other => format!("{other:?}"),
    })?;
    if matches!(kind, OrderKind::Stop) {
        return Ok(None);
    }
    if vehicle_access::aboard(world).is_some() {
        return Err("the NPC is in a vehicle; stop it first".into());
    }
    let place = |id: &str| live.places.iter().find(|p| p.id == id).map(|p| (p.frame.clone(), p.position));
    match kind {
        OrderKind::GoToPlace { place_id, .. } => Ok(place(place_id)),
        OrderKind::GoHome { .. } => place("maison").map(Some).ok_or_else(|| "home position unknown yet".into()),
        OrderKind::GoToPosition { position, frame, .. } => {
            // Orders without a frame are in the NPC's own one.
            let frame = frame.clone().or_else(|| world.my_parent()).unwrap_or_default();
            Ok(Some((frame, *position)))
        }
        _ => Err("not a movement order".into()),
    }
}

/// Run a resolved movement order to its end (arrival and hold, or stop).
pub async fn run(ctx: &ActionContext, kind: &OrderKind, target: Option<(String, Vec3)>) -> MoveOutcome {
    let r = match target {
        None => halt(ctx).await,
        Some((frame, position)) => walk(ctx, kind, &frame, position).await,
    };
    // The routine plans again from wherever the NPC now stands.
    ctx.state.set_status(NpcStatus::Idle);
    match r {
        Ok(()) => MoveOutcome::Done,
        Err(e) => MoveOutcome::Failed(e.to_string()),
    }
}

async fn client_action(ctx: &ActionContext, data: serde_json::Value) -> Result<()> {
    ctx.send.send("player", "client_action", data).await
}

async fn halt(ctx: &ActionContext) -> Result<()> {
    ctx.state.remove(FOLLOW_TARGET_KEY);
    ctx.state.set(FOLLOW_HALTED_KEY, json!(true));
    if let Some(vehicle) = vehicle_access::aboard(&ctx.world) {
        return brake_truck(ctx, &vehicle).await;
    }
    let frame = ctx.world.my_parent().unwrap_or_default();
    client_action(ctx, json!({ "action": "npc_arrived_ack", "uuid": frame })).await?;
    ctx.world.clear_arrived();
    if let Some(here) = ctx.world.my_position() {
        client_action(ctx, json!({ "action": "npc_go_to_position", "uuid": frame, "position": here })).await?;
    }
    Ok(())
}

async fn walk(ctx: &ActionContext, kind: &OrderKind, frame: &str, position: Vec3) -> Result<()> {
    ctx.state.set_status(NpcStatus::Walking);
    // A stale arrival would end the walk at once.
    client_action(ctx, json!({ "action": "npc_arrived_ack", "uuid": frame })).await?;
    ctx.world.clear_arrived();
    client_action(ctx, json!({ "action": "npc_go_to_position", "uuid": frame, "position": position })).await?;
    info!(npc = %ctx.npc_name, %frame, ?position, "moderation walk dispatched");

    let deadline = Instant::now() + WALK_TIMEOUT;
    while !ctx.world.npc_arrived() {
        if Instant::now() >= deadline {
            return Err(NpcError::Protocol(format!("no arrival after {}s", WALK_TIMEOUT.as_secs())));
        }
        time::sleep(POLL).await;
    }
    client_action(ctx, json!({ "action": "npc_arrived_ack", "uuid": frame })).await?;
    ctx.world.clear_arrived();
    let hold = kind.hold_s().unwrap_or(DEFAULT_HOLD_S).min(MAX_HOLD_S);
    time::sleep(Duration::from_secs(hold)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rand::{SeedableRng, rngs::StdRng};
    use serde_json::Value;

    use super::*;
    use crate::horizon::client::HorizonSender;

    fn ctx() -> (ActionContext, tokio::sync::mpsc::Receiver<Value>) {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let c = ActionContext {
            npc_name: "T".into(),
            world: Arc::new(WorldView::new("me".into())),
            state: Arc::new(NpcState::new()),
            send: HorizonSender::__test_new(tx),
            rng: StdRng::seed_from_u64(0),
            allowed_actions: None,
            depot_role: crate::depot::DepotRole::Uncoordinated,
            npc_id: None,
        };
        (c, rx)
    }

    fn spec() -> NpcSpec {
        serde_json::from_value(json!({ "uuid": "me" })).unwrap()
    }

    #[test]
    fn home_is_where_the_npc_spawned_and_unknown_places_are_refused() {
        let (c, _rx) = ctx();
        let home = OrderKind::GoHome { hold_s: None };
        assert!(resolve(&home, &spec(), &c.state, &c.world).is_err(), "not known yet");
        c.state.set(crate::actions::go_to_place::HOME_POSITION_KEY, json!({"x":1.0,"y":2.0,"z":3.0}));
        let (_, p) = resolve(&home, &spec(), &c.state, &c.world).unwrap().unwrap();
        assert_eq!(p, Vec3 { x: 1.0, y: 2.0, z: 3.0 });
        let nowhere = OrderKind::GoToPlace { place_id: "lune".into(), hold_s: None };
        assert!(resolve(&nowhere, &spec(), &c.state, &c.world).is_err());
        let ghost = OrderKind::GoToPosition { position: p, frame: Some("ghost".into()), hold_s: None };
        assert!(resolve(&ghost, &spec(), &c.state, &c.world).is_err(), "frame out of view");
    }

    #[tokio::test(start_paused = true)]
    async fn a_walk_that_never_arrives_fails_instead_of_hanging() {
        let (c, mut rx) = ctx();
        let k = OrderKind::GoHome { hold_s: Some(0) };
        let out = run(&c, &k, Some(("f".into(), Vec3::default()))).await;
        assert!(matches!(out, MoveOutcome::Failed(_)), "{out:?}");
        let sent: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
            .map(|m| m["data"]["action"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(sent, ["npc_arrived_ack", "npc_go_to_position"]);
        assert_eq!(c.state.status(), NpcStatus::Idle);
    }

    #[tokio::test(start_paused = true)]
    async fn an_arrival_is_acknowledged_then_held() {
        let (c, mut rx) = ctx();
        let world = Arc::clone(&c.world);
        tokio::spawn(async move {
            time::sleep(Duration::from_secs(5)).await;
            let f = crate::horizon::messages::GorcFrame {
                kind: crate::horizon::messages::GorcKind::UpdateProperty,
                object_id: "me".into(),
                object_type: "player".into(),
                channel: 0,
                player_id: None,
                timestamp: None,
                sub_event: None,
                data: json!({ "npc_arrived": true }),
            };
            world.apply(&f);
        });
        let t = Instant::now();
        let k = OrderKind::GoHome { hold_s: Some(20) };
        assert_eq!(run(&c, &k, Some(("f".into(), Vec3::default()))).await, MoveOutcome::Done);
        assert!(t.elapsed() >= Duration::from_secs(25), "held after the arrival");
        let n = std::iter::from_fn(|| rx.try_recv().ok()).filter(|m| m["data"]["action"] == "npc_arrived_ack").count();
        assert_eq!(n, 2);
    }

    #[tokio::test]
    async fn stop_ends_following() {
        let (c, _rx) = ctx();
        c.state.set(FOLLOW_TARGET_KEY, json!("alice"));
        assert_eq!(run(&c, &OrderKind::Stop, None).await, MoveOutcome::Done);
        assert!(c.state.get(FOLLOW_TARGET_KEY).is_none());
    }
}
