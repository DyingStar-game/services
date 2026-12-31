//! The mind's senses and hands in game: what it perceives as inputs, and how
//! each primitive is carried out with the NPC's own acts.

use std::time::Duration;

use serde_json::json;
use tokio::time::{self, Instant};
use tracing::{info, warn};

use super::{model::Primitive, utility::Inputs};
use crate::{
    actions::{
        go_to_place::{HOME_PARENT_KEY, HOME_POSITION_KEY},
        manual, ActionContext,
    },
    error::Result,
    horizon::messages::Vec3,
    npc::{spec::NpcSpec, state::NpcStatus},
    world::view::WorldView,
    world_data::WorldData,
};

/// Within this of a place, the NPC is there.
pub const AT_M: f64 = 8.0;
/// People this close count as nearby.
pub const NEARBY_M: f64 = 20.0;
/// Someone to meet may be this far.
pub const MEET_RANGE_M: f64 = 40.0;
/// Where to stand, facing whom one meets.
const MEET_STAND_M: f64 = 1.5;
/// A walk with no arrival after this has failed.
pub const WALK_TIMEOUT: Duration = Duration::from_secs(120);
/// An `action:` step's longest run.
const FOCUS: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(250);
/// The model has this long to open a conversation, before a written line does.
const OPEN_WAIT: Duration = Duration::from_secs(8);
/// What is said, met, by a mind without a model.
const SMALL_TALK: [&str; 4] = ["Salut !", "Ça va ?", "Belle journée, hein.", "Quoi de neuf ?"];
/// … and what is answered.
const SMALL_TALK_BACK: [&str; 4] =
    ["Salut, ça va bien.", "Tranquille, et toi ?", "Pas mal, pas mal.", "Toujours la même routine."];

fn dist(a: Vec3, b: Vec3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// A place by name: the NPC's own (`work`, `home`, or
/// their English names), else the nearest building of that kind it sees.
/// `(frame, position in it)`.
pub fn place(
    name: &str,
    spec: &NpcSpec,
    world: &WorldView,
    state: &crate::npc::state::NpcState,
) -> Option<(String, Vec3)> {
    let own = |p: &Option<crate::npc::spec::PlaceWhereWork>| p.as_ref().map(|p| (p.uuid.clone(), p.position));
    match name {
        // The place of the promise behind the goal under way.
        super::promise::PROMISED => super::promise::current(state)?.place.map(|p| (p.frame, p.position)),
        "work" => own(&spec.place_where_work),
        "home" => own(&spec.home).or_else(|| {
            let pos = serde_json::from_value(state.get(HOME_POSITION_KEY)?).ok()?;
            let frame = state.get(HOME_PARENT_KEY).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            Some((frame, pos))
        }),
        _ => {
            let wd = WorldData::shared()?;
            crate::llm::geography::place_named(world, &wd, name).map(|p| (p.frame, p.position))
        }
    }
}

/// How far the NPC is from a point of `frame`.
pub fn distance_to(world: &WorldView, frame: &str, at: Vec3) -> Option<f64> {
    let me = world.my_global_position()?;
    let target = world.resolve_global(at, (!frame.is_empty()).then_some(frame))?;
    Some(dist(me, target))
}

/// What the NPC perceives, as inputs (`docs/NPC_CERVEAU.md` §2): the places of
/// its mind, people nearby. The caller adds the time (`shift.*`, `hour`) and the
/// role.
pub fn senses(
    places: &[String],
    spec: &NpcSpec,
    world: &WorldView,
    state: &crate::npc::state::NpcState,
    social: &super::social::Social,
) -> Inputs {
    let mut i = Inputs::new();
    // Someone of the client came to talk to it, and is near.
    let invited = social.invitation(&world.my_uuid).is_some_and(|inv| {
        let (Some(me), Some(p)) = (world.my_global_position(), world.players.get(&inv.from)) else { return false };
        world.resolve_global(p.position, p.parent_id.as_deref()).is_some_and(|g| dist(g, me) <= MEET_RANGE_M)
    });
    i.insert("invited".into(), f64::from(u8::from(invited)));
    for p in places {
        let here =
            place(p, spec, world, state).and_then(|(f, at)| distance_to(world, &f, at)).is_some_and(|d| d <= AT_M);
        i.insert(format!("at.{p}"), f64::from(u8::from(here)));
    }
    // What it knows from the game's services (money, goods).
    if let Some(k) = super::knowledge::of(state) {
        i.extend(super::knowledge::inputs(&k));
    }
    // What it promised (`want.<goal>`), as strong as the promise.
    for p in super::promise::pending(state).into_iter().filter(|p| p.due()) {
        i.insert(format!("want.{}", p.goal), p.strength);
    }
    // What its conversations settled (`has.*`, set by a dialogue's node).
    for (k, v) in state.snapshot().board {
        if let Some(fact) = k.strip_prefix("fact:") {
            let x = v.as_f64().or_else(|| v.as_bool().map(|b| f64::from(u8::from(b)))).unwrap_or(0.0);
            i.insert(fact.to_string(), x);
        }
    }
    if let Some(me) = world.my_global_position() {
        let (mut npcs, mut players) = (0.0, 0.0);
        for p in world.players.iter() {
            let near =
                world.resolve_global(p.position, p.parent_id.as_deref()).is_some_and(|g| dist(g, me) <= NEARBY_M);
            match (near, p.is_npc) {
                (true, true) => npcs += 1.0,
                (true, false) => players += 1.0,
                _ => {}
            }
        }
        i.insert("nearby.npc".into(), npcs);
        i.insert("nearby.player".into(), players);
    }
    i
}

/// Walk there, `Ok(true)` once Godot says it arrived.
pub async fn walk(ctx: &mut ActionContext, frame: &str, at: Vec3) -> Result<bool> {
    let send = |data| ctx.send.send("player", "client_action", data);
    // A stale arrival would end the walk at once.
    send(json!({ "action": "npc_arrived_ack", "uuid": frame })).await?;
    ctx.world.clear_arrived();
    send(json!({ "action": "npc_go_to_position", "uuid": frame, "position": at })).await?;
    ctx.state.set_status(NpcStatus::Walking);
    let deadline = Instant::now() + WALK_TIMEOUT;
    while !ctx.world.npc_arrived() {
        if Instant::now() >= deadline {
            ctx.state.set_status(NpcStatus::Idle);
            return Ok(false);
        }
        time::sleep(POLL).await;
    }
    ctx.send.send("player", "client_action", json!({ "action": "npc_arrived_ack", "uuid": frame })).await?;
    ctx.world.clear_arrived();
    ctx.state.set_status(NpcStatus::Idle);
    Ok(true)
}

async fn face(ctx: &ActionContext, frame: &str, at: Vec3) -> Result<()> {
    ctx.send
        .send("player", "client_action", json!({ "action": "npc_face_position", "uuid": frame, "position": at }))
        .await
}

/// Carry out one primitive. `Ok(false)`: it did not get there (unknown place,
/// nobody to meet, no arrival…), the plan is redone. `partner`: whom `meet`
/// found, for `chat`.
pub async fn run(
    p: &Primitive,
    ctx: &mut ActionContext,
    spec: &NpcSpec,
    partner: &mut Option<String>,
    social: &super::social::Social,
) -> Result<bool> {
    match p {
        Primitive::WalkTo(name) => {
            let Some((frame, at)) = place(name, spec, &ctx.world, &ctx.state) else {
                warn!(npc = %ctx.npc_name, place = %name, "unknown place");
                return Ok(false);
            };
            walk(ctx, &frame, at).await
        }
        Primitive::Wait(s) => {
            time::sleep(Duration::from_secs(u64::from(*s))).await;
            Ok(true)
        }
        Primitive::Stroll(r) => {
            let Some((frame, at)) = crate::actions::take_a_walk::stroll_point(&ctx.world, *r, &mut ctx.rng) else {
                return Ok(false);
            };
            walk(ctx, &frame, at).await
        }
        Primitive::Meet(who) => {
            let in_view = |id: &str| {
                let x = ctx.world.players.get(id)?;
                Some((id.to_string(), x.parent_id.clone().unwrap_or_default(), x.position))
            };
            let mut answering = false;
            let found = match who.as_str() {
                // Whom it promised, if in view.
                super::promise::PROMISED => super::promise::current(&ctx.state).and_then(|p| in_view(&p.to)),
                // Who came to talk to it.
                super::social::INVITER => {
                    answering = true;
                    social.accept(&ctx.world.my_uuid).and_then(|from| in_view(&from))
                }
                _ => someone_to_meet(&ctx.world, &ctx.state),
            };
            let Some((uuid, frame, at)) = found else { return Ok(false) };
            if !answering {
                // It will know someone comes to talk to it: here if it is ours, through
                // the gateway whatever client plays it.
                social.invite(&ctx.world.my_uuid, &uuid);
                ctx.send.send("player", "client_action", json!({ "action": "npc_invite", "to": uuid })).await?;
            }
            let Some(me) = ctx.world.my_position() else { return Ok(false) };
            let mine = ctx.world.my_parent().unwrap_or_default();
            // Stand a little short of them, on our side, in their frame.
            let here = ctx.world.resolve_global(me, (!mine.is_empty()).then_some(mine.as_str()));
            let there = ctx.world.resolve_global(at, (!frame.is_empty()).then_some(frame.as_str()));
            let stand = match (here, there) {
                (Some(h), Some(t)) if dist(h, t) > MEET_STAND_M => {
                    let k = MEET_STAND_M / dist(h, t);
                    let back = Vec3 { x: (h.x - t.x) * k, y: (h.y - t.y) * k, z: (h.z - t.z) * k };
                    let d =
                        ctx.world.along_axes_of(back, (!frame.is_empty()).then_some(frame.as_str())).unwrap_or(back);
                    Vec3 { x: at.x + d.x, y: at.y + d.y, z: at.z + d.z }
                }
                _ => at,
            };
            info!(npc = %ctx.npc_name, partner = %uuid, "going to meet someone");
            if !walk(ctx, &frame, stand).await? {
                return Ok(false);
            }
            face(ctx, &frame, at).await?;
            *partner = Some(uuid);
            Ok(true)
        }
        Primitive::Chat(s) => {
            let Some(who) = partner.clone().filter(|w| ctx.world.players.contains_key(w)) else { return Ok(false) };
            if let Some(p) = ctx.world.players.get(&who) {
                face(ctx, p.parent_id.as_deref().unwrap_or(""), p.position).await?;
            }
            // Someone already spoke to it: it answers; a voice of its own (a model)
            // answers by itself (`llm_turn`).
            let spoken_to = ctx.world.players.get(&who).is_some_and(|p| p.conversation.is_some());
            let has_voice = spec.llm.is_some() && spec.action_profile.iter().any(|a| a == "llm_turn");
            // Its own model opens the conversation, in its voice; silent, a written line.
            let mut opened = false;
            if has_voice && !spoken_to {
                ctx.state.set(super::social::OPEN_KEY, json!(who));
                let deadline = Instant::now() + OPEN_WAIT;
                while Instant::now() < deadline && ctx.state.get(super::social::OPEN_KEY).is_some_and(|v| v.is_string())
                {
                    time::sleep(POLL).await;
                }
                opened = ctx.state.remove(super::social::OPEN_KEY).is_none();
            }
            if !opened && !(spoken_to && has_voice) {
                let lines = if spoken_to { &SMALL_TALK_BACK } else { &SMALL_TALK };
                let line = lines[ctx.rng.gen_range(0..lines.len())];
                ctx.send
                    .send(
                        "player",
                        "client_action",
                        json!({ "action": "dialog", "to": who, "text": line, "uuid": ctx.world.my_uuid }),
                    )
                    .await?;
            }
            ctx.state.talk_for(Duration::from_secs(u64::from(*s)));
            time::sleep(Duration::from_secs(u64::from(*s))).await;
            // Whoever had invited it: the talk is over.
            social.finish(&ctx.world.my_uuid);
            Ok(true)
        }
        Primitive::Routine(actions, seconds) => {
            routine(ctx, spec, actions, Duration::from_secs(u64::from(*seconds))).await?;
            Ok(true)
        }
        Primitive::Action(name) => match manual::focus(ctx, spec, name, FOCUS).await {
            Ok(()) => Ok(true),
            Err(e) => {
                warn!(npc = %ctx.npc_name, action = %name, error = %e, "action step failed");
                Ok(false)
            }
        },
    }
}

/// The service's arbitration among `actions` only, for `duration`: one at a
/// time, the registry picking by layer and priority as it always did.
async fn routine(ctx: &mut ActionContext, spec: &NpcSpec, actions: &[String], duration: Duration) -> Result<()> {
    let mut spec = spec.clone();
    spec.action_profile = actions.to_vec();
    let registry = crate::actions::ActionRegistry::from_spec(&spec, None);
    ctx.allowed_actions = None;
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        let Some(action) = registry.pick(ctx) else {
            time::sleep(POLL).await;
            continue;
        };
        let name = action.name();
        registry.mark_started(name);
        let left = deadline.saturating_duration_since(Instant::now());
        let r = time::timeout(left, action.run(ctx)).await;
        registry.mark_finished(name);
        match r {
            Ok(Err(e)) => warn!(npc = %ctx.npc_name, action = name, error = %e, "action failed"),
            Err(_) => break,
            Ok(Ok(())) => {}
        }
        time::sleep(POLL).await;
    }
    Ok(())
}

/// A friend counts as this much nearer.
const FRIEND_BONUS_M: f64 = 20.0;

/// The nearest other NPC in range, friends first: `(uuid, frame, position)`.
fn someone_to_meet(world: &WorldView, state: &crate::npc::state::NpcState) -> Option<(String, String, Vec3)> {
    let me = world.my_global_position()?;
    world
        .players
        .iter()
        .filter(|p| p.is_npc && p.uuid != world.my_uuid && !p.is_parleur())
        .filter_map(|p| {
            let d = dist(world.resolve_global(p.position, p.parent_id.as_deref())?, me);
            let bonus = if super::knowledge::is_friend(state, &p.uuid) { FRIEND_BONUS_M } else { 0.0 };
            (d <= MEET_RANGE_M)
                .then(|| (d - bonus, p.uuid.clone(), p.parent_id.clone().unwrap_or_default(), p.position))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, u, f, at)| (u, f, at))
}

use rand::Rng as _;
