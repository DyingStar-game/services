//! `/api/admin/npcs…`: the NPCs' identities (create, rename, enable, delete,
//! credentials), their live status as their clients report it, and their
//! events. What they do is their clients' (`docs/MIGRATION_CLIENT_MAISON.md`).

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::Caller,
    crypto::random_password,
    db::{
        self,
        events::EventFilter,
        npcs::{NpcFilter, NpcRow},
    },
    error::{NpcError, Result},
    npc::{
        manager::LiveStatus,
        provision::{self, CreateRequest},
    },
    state::AppState,
};

/// A row as the admin panel shows it: identity plus live status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcView {
    #[serde(flatten)]
    pub row: NpcRow,
    pub live: LiveStatus,
}

fn live(st: &AppState, id: Uuid) -> LiveStatus {
    st.remotes.get(id).map_or_else(LiveStatus::stopped, |r| r.live_status())
}

/// No `#[serde(flatten)]`: query strings lose the field types through it.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub enabled: Option<bool>,
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// Only NPCs in game (`true`) or not (`false`).
    pub online: Option<bool>,
}

pub async fn list(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Result<Json<Value>> {
    let filter = NpcFilter { enabled: q.enabled, q: q.q.filter(|s| !s.is_empty()), limit: q.limit, offset: q.offset };
    let (rows, total) = db::npcs::list(st.mgr.pool(), &filter).await?;
    let items: Vec<NpcView> = rows
        .into_iter()
        .map(|row| NpcView { live: live(&st, row.id), row })
        .filter(|v| q.online.is_none_or(|o| v.live.connected == o))
        .collect();
    Ok(Json(json!({ "items": items, "total": total })))
}

pub async fn create(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<CreateRequest>,
) -> Result<(StatusCode, Json<Value>)> {
    caller.require_admin()?;
    req.validate()?;
    let by = caller.label();
    let mut created = Vec::new();
    let mut errors = Vec::new();
    for _ in 0..req.count {
        match provision::create_one(&st.mgr, &req, Some(&by)).await {
            Ok(row) => created.push(row),
            Err(e) => {
                errors.push(e.to_string());
                // Keycloak or the database is down: no point going on.
                if matches!(e, NpcError::Upstream { .. } | NpcError::Db(_) | NpcError::Config(_)) {
                    if created.is_empty() {
                        return Err(e);
                    }
                    break;
                }
            }
        }
    }
    if created.is_empty() {
        return Err(NpcError::Conflict(errors.join("; ")));
    }
    let items: Vec<NpcView> = created.into_iter().map(|row| NpcView { row, live: LiveStatus::stopped() }).collect();
    Ok((StatusCode::CREATED, Json(json!({ "created": items, "errors": errors }))))
}

pub async fn get(State(st): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let row = db::npcs::require(st.mgr.pool(), id).await?;
    Ok(Json(json!({ "npc": NpcView { live: live(&st, id), row } })))
}

/// `Some(None)` for an explicit `null`, `None` when the field is absent.
fn double<'de, D, T>(d: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NpcPatch {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub enabled: Option<bool>,
    #[serde(default, deserialize_with = "double")]
    pub planet: Option<Option<String>>,
    #[serde(default, deserialize_with = "double")]
    pub notes: Option<Option<String>>,
}

/// Apply `p` to `row` and check the result. Returns whether the names changed.
pub fn apply_patch(row: &mut NpcRow, p: NpcPatch) -> Result<bool> {
    let old_names = (row.first_name.clone(), row.last_name.clone());
    if let Some(v) = p.first_name {
        row.first_name = non_empty(v, "firstName")?;
    }
    if let Some(v) = p.last_name {
        row.last_name = non_empty(v, "lastName")?;
    }
    let renamed = old_names != (row.first_name.clone(), row.last_name.clone());
    if renamed {
        row.display_name = format!("{} {}", row.first_name, row.last_name);
    }
    if let Some(v) = p.enabled {
        row.enabled = v;
    }
    if let Some(v) = p.planet {
        row.planet = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    if let Some(v) = p.notes {
        row.notes = v;
    }
    Ok(renamed)
}

fn non_empty(v: String, field: &str) -> Result<String> {
    let v = v.trim().to_string();
    if v.is_empty() || v.len() > 64 {
        return Err(NpcError::BadRequest(format!("{field} must be 1 to 64 characters")));
    }
    Ok(v)
}

pub async fn patch(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(p): Json<NpcPatch>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let mut row = db::npcs::require(st.mgr.pool(), id).await?;
    let renamed = apply_patch(&mut row, p)?;
    if renamed {
        if db::npcs::display_name_taken(st.mgr.pool(), &row.display_name).await? {
            return Err(NpcError::Conflict(format!("an NPC is already named {}", row.display_name)));
        }
        st.mgr.kc.update_profile(id, &row.first_name, &row.last_name, &row.display_name).await?;
    }
    let row = db::npcs::save(st.mgr.pool(), &row).await?;
    st.mgr.events().info(id, "updated", format!("edited by {}", caller.label()), None);
    if renamed {
        // The name is in the token: log in again so Horizon shows the new one
        // at the next connection.
        st.mgr.svc.tokens.forget(id).await;
    }
    if !row.enabled {
        st.remotes.close(id);
    }
    Ok(Json(json!({ "npc": NpcView { live: live(&st, id), row } })))
}

pub async fn delete(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    st.mgr.delete_npc(id).await?;
    st.remotes.close(id);
    Ok(StatusCode::NO_CONTENT)
}

async fn set_enabled(st: &AppState, caller: &Caller, id: Uuid, enabled: bool) -> Result<Json<Value>> {
    caller.require_admin()?;
    db::npcs::require(st.mgr.pool(), id).await?;
    db::npcs::set_enabled(st.mgr.pool(), &[id], enabled).await?;
    if !enabled {
        st.remotes.close(id);
    }
    let row = db::npcs::require(st.mgr.pool(), id).await?;
    Ok(Json(json!({ "npc": NpcView { live: live(st, id), row } })))
}

/// May play: its client brings it in at its next roster.
pub async fn spawn(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    set_enabled(&st, &caller, id, true).await
}

/// May no longer play: out of game now.
pub async fn despawn(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    set_enabled(&st, &caller, id, false).await
}

pub async fn reset_credentials(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    db::npcs::require(st.mgr.pool(), id).await?;
    st.mgr.svc.tokens.rotate(id, &random_password()).await?;
    st.mgr.events().info(id, "credentials_rotated", format!("password reset by {}", caller.label()), None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkRequest {
    /// `spawn`, `despawn` or `delete`.
    pub action: String,
    /// The NPCs to act on…
    #[serde(default)]
    pub ids: Option<Vec<Uuid>>,
    /// …or how many to pick (spawn: oldest disabled; despawn/delete: most
    /// recent enabled first).
    #[serde(default)]
    pub count: Option<i64>,
}

pub async fn bulk(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<BulkRequest>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let pool = st.mgr.pool();
    let ids = match (&req.ids, req.count) {
        (Some(ids), None) => ids.clone(),
        (None, Some(n)) if (1..=1000).contains(&n) => db::npcs::pick_for_toggle(pool, req.action == "spawn", n).await?,
        _ => return Err(NpcError::BadRequest("give either ids or count (1..=1000)".into())),
    };
    let mut errors = Vec::new();
    let affected = match req.action.as_str() {
        "spawn" => db::npcs::set_enabled(pool, &ids, true).await?,
        "despawn" => db::npcs::set_enabled(pool, &ids, false).await?,
        "delete" => {
            let mut done = Vec::new();
            for id in &ids {
                match st.mgr.delete_npc(*id).await {
                    Ok(()) => done.push(*id),
                    Err(e) => errors.push(format!("{id}: {e}")),
                }
            }
            done
        }
        _ => return Err(NpcError::BadRequest("action must be spawn, despawn or delete".into())),
    };
    if req.action != "spawn" {
        for id in &affected {
            st.remotes.close(*id);
        }
    }
    st.mgr.events().global(
        "bulk",
        format!("{} {} NPC(s) by {}", req.action, affected.len(), caller.label()),
        Some(json!({ "action": req.action, "count": affected.len() })),
    );
    Ok(Json(json!({ "affected": affected, "errors": errors })))
}

pub async fn npc_events(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    Query(f): Query<EventFilter>,
) -> Result<Json<Value>> {
    let items = db::events::list(st.mgr.pool(), Some(id), &f).await?;
    Ok(Json(json!({ "items": items })))
}

pub async fn all_events(State(st): State<AppState>, Query(f): Query<EventFilter>) -> Result<Json<Value>> {
    let items = db::events::list(st.mgr.pool(), None, &f).await?;
    Ok(Json(json!({ "items": items })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    pub(crate) fn row() -> NpcRow {
        NpcRow {
            id: Uuid::new_v4(),
            login: "npc-abc123".into(),
            password_enc: vec![],
            password_key_id: 1,
            first_name: "Jean".into(),
            last_name: "Caisse".into(),
            display_name: "Jean Caisse".into(),
            enabled: true,
            planet: None,
            kc_state: "ready".into(),
            kc_error: None,
            last_seen_at: None,
            notes: None,
            created_by: None,
            created_at: OffsetDateTime::now_utc(),
            updated_at: OffsetDateTime::now_utc(),
        }
    }

    fn patch(v: Value) -> NpcPatch {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn patch_distinguishes_null_from_absent() {
        let p = patch(json!({ "planet": null }));
        assert_eq!(p.planet, Some(None));
        assert_eq!(patch(json!({})).planet, None);
        assert!(serde_json::from_value::<NpcPatch>(json!({ "password": "x" })).is_err());
        assert!(serde_json::from_value::<NpcPatch>(json!({ "role": "villager" })).is_err(), "its client's");
    }

    #[test]
    fn rename_rebuilds_display_name() {
        let mut r = row();
        let renamed = apply_patch(&mut r, patch(json!({ "firstName": " Alain ", "lastName": "Deloin" }))).unwrap();
        assert!(renamed);
        assert_eq!(r.display_name, "Alain Deloin");
        assert!(!apply_patch(&mut r, patch(json!({ "enabled": false }))).unwrap());
        assert!(apply_patch(&mut r, patch(json!({ "firstName": "" }))).is_err());
        apply_patch(&mut r, patch(json!({ "planet": " tarsis_3 " }))).unwrap();
        assert_eq!(r.planet.as_deref(), Some("tarsis_3"));
    }
}
