//! Population engine admin API: settings (live), the clock and the daily history. Reads need a
//! moderation role, writes need `admin`.

use axum::{extract::{Query, State}, http::StatusCode, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::Caller;
use crate::db::population as db;
use crate::error::{AppError, Result};
use crate::population::Settings;
use crate::state::AppState;

pub async fn state(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "state": db::state(&st.pool).await?, "defaults": Settings::known_keys().map(|k| (k, Settings::default().get(k))).collect::<std::collections::BTreeMap<_, _>>() })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateUpdate {
    pub enabled: Option<bool>,
    pub seed: Option<i64>,
}

pub async fn update_state(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<StateUpdate>) -> Result<Json<Value>> {
    c.require_admin()?;
    if let Some(enabled) = body.enabled {
        db::set_enabled(&st.pool, enabled).await?;
    }
    if let Some(seed) = body.seed {
        db::set_seed(&st.pool, seed).await?;
    }
    Ok(Json(json!({ "state": db::state(&st.pool).await? })))
}

pub async fn list_settings(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::list_settings(&st.pool).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingBody {
    /// `default`, `type` or `village`.
    pub scope: String,
    /// The village type or the village id; empty for `default`.
    #[serde(default)]
    pub scope_key: String,
    pub key: String,
    /// `null` removes the override (the layer below applies again).
    pub value: Option<f64>,
}

pub async fn put_setting(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<SettingBody>) -> Result<StatusCode> {
    c.require_admin()?;
    if !Settings::is_known(&body.key) {
        return Err(AppError::BadRequest(format!("unknown setting {}", body.key)));
    }
    match body.scope.as_str() {
        "default" if body.scope_key.is_empty() => {}
        "type" if !body.scope_key.is_empty() => {}
        "village" if body.scope_key.parse::<Uuid>().is_ok() => {}
        _ => return Err(AppError::BadRequest("scope must be default (no key), type (village type) or village (uuid)".into())),
    }
    match body.value {
        Some(v) if v.is_finite() => db::put_setting(&st.pool, &body.scope, &body.scope_key, &body.key, v).await?,
        Some(_) => return Err(AppError::BadRequest("value must be a finite number".into())),
        None => {
            db::delete_setting(&st.pool, &body.scope, &body.scope_key, &body.key).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQuery {
    pub village: Option<Uuid>,
    pub limit: Option<i64>,
}

pub async fn history(State(st): State<AppState>, Query(q): Query<HistoryQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::history(&st.pool, q.village, q.limit.unwrap_or(500)).await? })))
}
