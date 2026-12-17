//! `/api/admin/npcs/{id}/…`: moderators act on an NPC, whether it runs here or
//! on a player's client (`docs/NPC_GATEWAY.md`). Every intervention is audited
//! under its author's name.

use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

use axum::{
    extract::{Path, Query, State},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::Caller,
    db,
    error::{NpcError, Result},
    gateway::{
        audit::{self, Outcome},
        control::{AckResult, QueryKind},
        mute::{Mute, MuteState, MODERATOR_MAX_MUTE_S},
        now_s,
        order::{Order, OrderKind, MAX_HOLD_S},
        slot::{Moderation, MoveOutcome},
        Role,
    },
    state::AppState,
};

/// A refusal shows quickly; past this the order is under way.
const FIRST_ANSWER: Duration = Duration::from_secs(2);
const MAX_REASON: usize = 500;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reason {
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuietBody {
    pub duration_s: Option<u64>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MoveBody {
    /// `go_to_place`, `go_to_position` or `go_home`, as on the control channel.
    #[serde(flatten)]
    pub kind: OrderKind,
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForgetBody {
    pub memory_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DialogueBody {
    /// A dialogue tree in YAML (`docs/NPC_DIALOGUES.md`), for this session.
    pub yaml: Option<String>,
    /// The id of one of its dialogues to open now…
    pub open: Option<String>,
    /// … for this player.
    pub player: Option<Uuid>,
    pub reason: Option<String>,
}

/// One dialogue for many remote NPCs: those listed, or every one connected.
/// Who among them uses it (a role, a place) is said by the tree's own `when:`
/// (`role.*`, `at.*`), weighed by each client.
#[derive(Debug, Deserialize)]
pub struct DialogueToMany {
    pub yaml: String,
    /// Empty or absent: every remote NPC connected now.
    #[serde(default)]
    pub npcs: Vec<Uuid>,
    pub reason: Option<String>,
}

/// NPCs one broadcast may reach.
const MAX_BROADCAST: usize = 2000;

#[derive(Debug, Deserialize)]
pub struct MemoryQuery {
    pub filter: Option<String>,
    pub page: Option<String>,
}

/// What moderates a running NPC, wherever its brain is, and whether it is in game.
async fn slot_of(st: &AppState, id: Uuid) -> Option<(Arc<Moderation>, bool)> {
    let r = st.remotes.get(id)?;
    Some((Arc::clone(&r.live.moderation), r.live.in_game.load(Ordering::Relaxed)))
}

/// Is `id` an NPC known here, or one connected from outside?
async fn require(st: &AppState, id: Uuid) -> Result<()> {
    if st.remotes.get(id).is_some() {
        return Ok(());
    }
    // A sanctioned remote NPC is offline but must stay reachable to be released.
    let m = db::moderation::get(st.mgr.pool(), id).await?;
    if m.muted || m.quarantined || m.banned {
        return Ok(());
    }
    db::npcs::require(st.mgr.pool(), id).await.map(|_| ())
}

fn make(caller: &Caller, kind: OrderKind, reason: Option<String>) -> Result<Order> {
    let reason = reason.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    if reason.as_ref().is_some_and(|r| r.chars().count() > MAX_REASON) {
        return Err(NpcError::BadRequest(format!("reason longer than {MAX_REASON} characters")));
    }
    if kind.min_role() == Role::Admin {
        caller.require_admin()?;
    }
    if kind.is_sanction() && reason.is_none() {
        return Err(NpcError::BadRequest("a sanction needs a reason".into()));
    }
    if kind.hold_s().is_some_and(|h| h > MAX_HOLD_S) {
        return Err(NpcError::BadRequest(format!("hold_s must be at most {MAX_HOLD_S}")));
    }
    Ok(Order {
        order_id: Uuid::new_v4().to_string(),
        kind,
        moderator: caller.label(),
        reason,
        expires_at: Some(now_s() + 30),
    })
}

/// Record an intervention: durable audit, and the NPC's own event feed.
async fn record(
    st: &AppState,
    caller: &Caller,
    id: Uuid,
    order: &Order,
    out: Outcome,
    detail: Option<String>,
) -> Result<()> {
    let (kind, mut data) = audit::record(order, out);
    if let Some(d) = detail {
        data["detail"] = json!(d);
    }
    db::moderation::audit(st.mgr.pool(), id, caller.id, &kind, &data).await?;
    // npc_events references the roster: a remote NPC has no row there.
    if db::npcs::require(st.mgr.pool(), id).await.is_ok() {
        let msg = format!("{} by {}: {}", order.kind.name(), caller.label(), out.as_str());
        st.mgr.events().info(id, &kind, msg, Some(data));
    }
    Ok(())
}

fn from_ack(a: Option<AckResult>) -> Outcome {
    match a {
        Some(AckResult::Done) => Outcome::Done,
        Some(AckResult::Failed) => Outcome::Failed,
        Some(AckResult::Refused) => Outcome::Refused,
        Some(AckResult::Accepted) => Outcome::Accepted,
        None => Outcome::NonCooperative,
    }
}

fn answer(order: &Order, out: Outcome) -> Json<Value> {
    Json(json!({ "orderId": order.order_id, "outcome": out.as_str() }))
}

/// Relay to a remote NPC; `None` when it has no channel.
async fn relay(st: &AppState, caller: &Caller, id: Uuid, order: &Order) -> Result<Option<Outcome>> {
    let Some(remote) = st.remotes.get(id) else { return Ok(None) };
    let mut a = remote.order(order.clone()).await;
    let out = from_ack(a.first);
    record(st, caller, id, order, out, None).await?;
    if out == Outcome::Accepted {
        let (st, caller, order) = (st.clone(), caller.clone(), order.clone());
        tokio::spawn(async move {
            // A walk and its hold; a channel lost meanwhile ends the wait too.
            let limit = Duration::from_secs(MAX_HOLD_S + 600);
            let end = tokio::time::timeout(limit, a.rest.recv()).await.ok().flatten();
            let out = end.map(|e| from_ack(Some(e))).unwrap_or(Outcome::Failed);
            if let Err(e) = record(&st, &caller, id, &order, out, None).await {
                tracing::error!(npc_id = %id, error = %e, "cannot audit the end of an order");
            }
        });
    }
    Ok(Some(out))
}

pub async fn status(State(st): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    require(&st, id).await?;
    let row = db::moderation::get(st.mgr.pool(), id).await?;
    let active = MuteState::restored(row.mute()).active(now_s()).cloned();
    let audit = db::moderation::audit_of(st.mgr.pool(), id, 50).await?;
    Ok(Json(json!({
        "mute": active,
        "quarantined": row.quarantined,
        "banned": row.banned,
        "remote": st.remotes.get(id).map(|r| r.view()),
        "audit": audit,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    kind: Option<String>,
    npc: Option<Uuid>,
    before: Option<i64>,
    limit: Option<i64>,
}

/// Every intervention on every NPC, newest first (`before`: the `id` to continue after).
pub async fn audit_log(State(st): State<AppState>, Query(q): Query<AuditQuery>) -> Result<Json<Value>> {
    let items =
        db::moderation::audit_all(st.mgr.pool(), q.kind.as_deref(), q.npc, q.before, q.limit.unwrap_or(50)).await?;
    let next = items.last().map(|e| e.id);
    Ok(Json(json!({ "items": items, "next": next })))
}

pub async fn remotes(State(st): State<AppState>) -> Json<Value> {
    let items: Vec<Value> = st.remotes.list().into_iter().map(|(id, v)| json!({ "id": id, "client": v })).collect();
    Json(json!({ "items": items }))
}

pub async fn quiet(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<QuietBody>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let mut order = make(&caller, OrderKind::Quiet { duration_s: b.duration_s }, b.reason)?;
    let mute = MuteState::default()
        .quiet(
            now_s(),
            caller.gateway_role(),
            &order.moderator,
            order.reason.as_deref(),
            b.duration_s,
            MODERATOR_MAX_MUTE_S,
        )
        .map_err(|_| NpcError::BadRequest("a moderator must give durationS".into()))?;
    // What is relayed and audited is the silence in force, not the one asked for.
    order.kind = OrderKind::Quiet { duration_s: mute.until_s.map(|u| u.saturating_sub(now_s())) };
    apply_mute(&st, &caller, id, &order, Some(mute)).await
}

pub async fn unquiet(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let order = make(&caller, OrderKind::Unquiet, None)?;
    apply_mute(&st, &caller, id, &order, None).await
}

async fn apply_mute(
    st: &AppState,
    caller: &Caller,
    id: Uuid,
    order: &Order,
    mute: Option<Mute>,
) -> Result<Json<Value>> {
    // Stored first: it survives a restart and reaches an NPC that is offline.
    db::moderation::set_mute(st.mgr.pool(), id, mute.as_ref()).await?;
    if let Some((slot, _)) = slot_of(st, id).await {
        slot.set_mute(mute);
    }
    record(st, caller, id, order, Outcome::Done, None).await?;
    Ok(answer(order, Outcome::Done))
}

pub async fn move_npc(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<MoveBody>,
) -> Result<Json<Value>> {
    if b.kind.name() != "move" {
        return Err(NpcError::BadRequest("kind must be go_to_place, go_to_position or go_home".into()));
    }
    movement(st, caller, id, b.kind, b.reason).await
}

pub async fn stop(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Reason>,
) -> Result<Json<Value>> {
    movement(st, caller, id, OrderKind::Stop, b.reason).await
}

async fn movement(
    st: AppState,
    caller: Caller,
    id: Uuid,
    kind: OrderKind,
    reason: Option<String>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let order = make(&caller, kind, reason)?;
    let Some((slot, true)) = slot_of(&st, id).await else {
        return Err(NpcError::Conflict("this NPC is not in game".into()));
    };
    let mut rx = slot.command(order.kind.clone());
    let settle = |r: std::result::Result<MoveOutcome, _>| match r {
        Ok(MoveOutcome::Done) => (Outcome::Done, None),
        Ok(MoveOutcome::Failed(d)) => (Outcome::Failed, Some(d)),
        Ok(MoveOutcome::Refused(d)) => (Outcome::Refused, Some(d)),
        Err(_) => (Outcome::Failed, Some("superseded, or the session was lost".to_string())),
    };
    match tokio::time::timeout(FIRST_ANSWER, &mut rx).await {
        Ok(r) => {
            let (out, detail) = settle(r);
            record(&st, &caller, id, &order, out, detail.clone()).await?;
            Ok(Json(json!({ "orderId": order.order_id, "outcome": out.as_str(), "detail": detail })))
        }
        Err(_) => {
            record(&st, &caller, id, &order, Outcome::Accepted, None).await?;
            let json = answer(&order, Outcome::Accepted);
            tokio::spawn(async move {
                let (out, detail) = settle(rx.await);
                if let Err(e) = record(&st, &caller, id, &order, out, detail).await {
                    tracing::error!(npc_id = %id, error = %e, "cannot audit the end of an order");
                }
            });
            Ok(json)
        }
    }
}

pub async fn kick(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Reason>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let order = make(&caller, OrderKind::Kick, b.reason)?;
    expel(&st, &caller, id, &order).await
}

/// Cut an NPC: it loses its channel, hence its game session.
async fn expel(st: &AppState, caller: &Caller, id: Uuid, order: &Order) -> Result<Json<Value>> {
    st.remotes.close(id);
    record(st, caller, id, order, Outcome::Done, None).await?;
    Ok(answer(order, Outcome::Done))
}

pub async fn quarantine(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Reason>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let order = make(&caller, OrderKind::Quarantine, b.reason)?;
    db::moderation::set_quarantined(st.mgr.pool(), id, true).await?;
    expel(&st, &caller, id, &order).await
}

pub async fn ban(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Reason>,
) -> Result<Json<Value>> {
    require(&st, id).await?;
    let order = make(&caller, OrderKind::BanWorker, b.reason)?;
    db::moderation::set_banned(st.mgr.pool(), id, true).await?;
    expel(&st, &caller, id, &order).await
}

pub async fn unquarantine(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    db::moderation::set_quarantined(st.mgr.pool(), id, false).await?;
    lifted(&st, &caller, id, "mod_unquarantine").await
}

pub async fn unban(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    db::moderation::set_banned(st.mgr.pool(), id, false).await?;
    lifted(&st, &caller, id, "mod_unban_worker").await
}

async fn lifted(st: &AppState, caller: &Caller, id: Uuid, kind: &str) -> Result<Json<Value>> {
    db::moderation::audit(
        st.mgr.pool(),
        id,
        caller.id,
        kind,
        &json!({ "moderator": caller.label(), "outcome": "done" }),
    )
    .await?;
    Ok(Json(json!({ "outcome": "done" })))
}

/// Memory of a remote NPC: its client's word, not evidence (§11).
pub async fn remote_memories(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Query(q): Query<MemoryQuery>,
) -> Result<Json<Value>> {
    let remote = remote(&st, id)?;
    // Audited before reading: an attempt counts as well.
    db::moderation::audit(
        st.mgr.pool(),
        id,
        caller.id,
        "mod_memory_read",
        &json!({ "moderator": caller.label(), "filter": q.filter, "page": q.page }),
    )
    .await?;
    remote.query(QueryKind::MemoryList { filter: q.filter }, q.page, &caller.label()).await.map(Json)
}

pub async fn forget(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<ForgetBody>,
) -> Result<Json<Value>> {
    remote(&st, id)?;
    let order = make(&caller, OrderKind::Forget { memory_id: b.memory_id }, b.reason)?;
    match relay(&st, &caller, id, &order).await? {
        Some(out) => Ok(answer(&order, out)),
        None => Err(NpcError::NotFound("remote NPC".into())),
    }
}

/// A game master gives a remote NPC a dialogue and/or opens one for a player.
/// The tree is checked here and relayed; nothing of it is kept.
pub async fn dialogue(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<DialogueBody>,
) -> Result<Json<Value>> {
    remote(&st, id)?;
    if b.yaml.is_none() && b.open.is_none() {
        return Err(NpcError::BadRequest("`yaml`, `open`, or both".into()));
    }
    if b.open.is_some() != b.player.is_some() {
        return Err(NpcError::BadRequest("`open` goes with `player`".into()));
    }
    if let Some(y) = &b.yaml {
        crate::dialogue::Dialogue::parse(y)?;
    }
    let kind = OrderKind::Dialogue { yaml: b.yaml, open: b.open, player: b.player.map(|p| p.to_string()) };
    let order = make(&caller, kind, b.reason)?;
    match relay(&st, &caller, id, &order).await? {
        Some(out) => Ok(answer(&order, out)),
        None => Err(NpcError::NotFound("remote NPC".into())),
    }
}

/// A game master gives one dialogue to many remote NPCs at once.
pub async fn dialogue_to_many(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<DialogueToMany>,
) -> Result<Json<Value>> {
    crate::dialogue::Dialogue::parse(&b.yaml)?;
    let targets: Vec<Uuid> =
        if b.npcs.is_empty() { st.remotes.list().into_iter().map(|(id, _)| id).collect() } else { b.npcs };
    if targets.len() > MAX_BROADCAST {
        return Err(NpcError::BadRequest(format!("at most {MAX_BROADCAST} NPCs at once")));
    }
    let mut sent = Vec::new();
    let mut absent = Vec::new();
    for id in targets {
        let kind = OrderKind::Dialogue { yaml: Some(b.yaml.clone()), open: None, player: None };
        let order = make(&caller, kind, b.reason.clone())?;
        match relay(&st, &caller, id, &order).await? {
            Some(out) => sent.push(json!({ "npc": id, "orderId": order.order_id, "outcome": out.as_str() })),
            None => absent.push(id),
        }
    }
    Ok(Json(json!({ "sent": sent, "absent": absent })))
}

fn remote(st: &AppState, id: Uuid) -> Result<Arc<crate::gateway::remote::Remote>> {
    st.remotes.get(id).ok_or_else(|| NpcError::NotFound(format!("remote NPC {id}")))
}
