//! `/api/admin/gateway-tokens`: who may play NPCs through the gateway, how many
//! its client may declare, with which services. Reads need a moderation role,
//! writes `admin`.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{auth::Caller, db::gateway_tokens as tokens, error::Result, state::AppState};

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub label: String,
    #[serde(default)]
    pub max_npcs: i32,
    /// Open by default: a token is blocked, not granted.
    #[serde(default = "yes")]
    pub vehicles: bool,
    /// The game's services its NPCs may use: `{"social": "read" | "write", …}`;
    /// every service, to act in, unless said otherwise. `{}` blocks them all.
    #[serde(default = "crate::gateway::services::all")]
    pub services: crate::gateway::services::Grants,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Patch {
    pub max_npcs: Option<i32>,
    pub vehicles: Option<bool>,
    pub services: Option<crate::gateway::services::Grants>,
    /// Writes to the game's services per hour (0: no limit); `null` goes back to the default.
    #[serde(default, deserialize_with = "some")]
    pub writes_per_hour: Option<Option<i32>>,
    /// Sentences per minute for each NPC (1..=600); `null` goes back to the default.
    #[serde(default, deserialize_with = "some")]
    pub say_per_minute: Option<Option<i32>>,
}

/// Tells an absent field (leave it) from a `null` one (back to the default).
fn some<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<i32>>, D::Error> {
    Option::<i32>::deserialize(d).map(Some)
}

fn trace(st: &AppState, caller: &Caller, what: &str, data: Value) {
    st.mgr.events().global("gateway_token", format!("{what} by {}", caller.label()), Some(data));
}

async fn close_all(st: &AppState, id: Uuid) -> Result<()> {
    for npc in tokens::npcs(st.mgr.pool(), id).await? {
        st.remotes.close(npc);
    }
    Ok(())
}

fn check_services(s: &crate::gateway::services::Grants) -> Result<()> {
    match s.keys().find(|k| !crate::gateway::services::SERVICES.contains(&k.as_str())) {
        Some(k) => Err(crate::error::NpcError::BadRequest(format!(
            "unknown service '{k}' (one of: {})",
            crate::gateway::services::SERVICES.join(", ")
        ))),
        None => Ok(()),
    }
}

pub async fn list(State(st): State<AppState>) -> Result<Json<Value>> {
    let mut items = Vec::new();
    for t in tokens::all(st.mgr.pool()).await? {
        let npcs = tokens::npcs(st.mgr.pool(), t.id).await?;
        let connected = npcs.iter().filter(|n| st.remotes.get(**n).is_some()).count();
        let hour_ago = crate::gateway::now_s().saturating_sub(3600);
        // The client's health: when it was last heard, and how often its channels dropped.
        let last_seen = npcs.iter().filter_map(|n| st.remotes.get(*n)).map(|r| r.view().last_seen).max();
        let drops = npcs.iter().map(|n| st.remotes.drops_since(*n, hour_ago)).sum::<usize>();
        let mut v = serde_json::to_value(&t)?;
        v["npcs"] = json!(npcs);
        v["connected"] = json!(connected);
        v["declared"] = json!(npcs.len());
        v["lastSeen"] = json!(last_seen);
        v["dropsLastHour"] = json!(drops);
        items.push(v);
    }
    Ok(Json(json!({ "items": items })))
}

/// The key is shown this once.
pub async fn create(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<Create>,
) -> Result<(StatusCode, Json<Value>)> {
    caller.require_admin()?;
    check_services(&b.services)?;
    let (t, key) =
        tokens::create(st.mgr.pool(), &b.label, b.max_npcs, b.vehicles, &b.services, &caller.label()).await?;
    trace(
        &st,
        &caller,
        "created",
        json!({ "token": t.id, "label": t.label, "maxNpcs": t.max_npcs, "vehicles": t.vehicles }),
    );
    Ok((StatusCode::CREATED, Json(json!({ "token": t, "key": key }))))
}

pub async fn patch(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Patch>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    if let Some(s) = &b.services {
        check_services(s)?;
    }
    let rates = tokens::Rates { writes_per_hour: b.writes_per_hour, say_per_minute: b.say_per_minute };
    let t = tokens::update(st.mgr.pool(), id, b.max_npcs, b.vehicles, b.services.as_ref(), rates).await?;
    if b.vehicles.is_some() || b.services.is_some() || rates.writes_per_hour.is_some() || rates.say_per_minute.is_some()
    {
        // The grant and the rates are read when a channel opens.
        close_all(&st, id).await?;
    }
    trace(&st, &caller, "changed", json!({ "token": id, "maxNpcs": t.max_npcs, "vehicles": t.vehicles }));
    Ok(Json(json!({ "token": t })))
}

pub async fn rotate(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let key = tokens::rotate(st.mgr.pool(), id).await?;
    close_all(&st, id).await?;
    trace(&st, &caller, "key rotated", json!({ "token": id }));
    Ok(Json(json!({ "key": key })))
}

/// The token and the NPCs its client declared: accounts and rows.
pub async fn delete(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    tokens::get(st.mgr.pool(), id).await?;
    let npcs = tokens::npcs(st.mgr.pool(), id).await?;
    for n in &npcs {
        st.remotes.close(*n);
        st.mgr.delete_npc(*n).await?;
    }
    tokens::delete(st.mgr.pool(), id).await?;
    trace(&st, &caller, "deleted", json!({ "token": id, "npcs": npcs }));
    Ok(StatusCode::NO_CONTENT)
}
