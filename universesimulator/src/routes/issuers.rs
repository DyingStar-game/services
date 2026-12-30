//! Who may offer a mission written by hand, what they have to pay it, and funding them (ADR 0032).

use axum::{extract::{Path, State}, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::info;
use uuid::Uuid;

use super::reads::federation;
use crate::auth::Caller;
use crate::clients::INSUFFICIENT_FUNDS_CODES;
use crate::db::{catalog::Federation, issuers::{self, Issuer}};
use crate::error::{AppError, Result};
use crate::state::AppState;

/// What one transfer may move: what the dearest written mission costs.
pub const MOST_CREDITS: i64 = 100_000;

pub async fn known(st: &AppState, id: Uuid) -> Result<(Issuer, Federation)> {
    let issuer = issuers::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("issuer {id}")))?;
    let fed = federation(st, Some(issuer.federation_id)).await?;
    Ok((issuer, fed))
}

pub async fn list(State(st): State<AppState>) -> Result<Json<serde_json::Value>> {
    Ok(Json(json!({ "issuers": issuers::list(&st.pool).await? })))
}

/// Who may fund the issuer, and what they have.
#[derive(Debug, Serialize)]
pub struct Funder {
    pub id: Uuid,
    pub name: String,
    pub balance: i64,
}

#[derive(Debug, Serialize)]
pub struct Purse {
    pub balance: i64,
    /// The power it depends on; none for the power itself, whose treasury the simulator keeps up (ADR 0009).
    pub funder: Option<Funder>,
}

async fn purse_of(st: &AppState, issuer: &Issuer, fed: &Federation) -> Result<Purse> {
    let economie = &st.clients.economie;
    let balance = economie.treasury_balance(&issuer.issuer_type, issuer.id, &fed.currency).await?;
    let funder = if issuer.id == fed.political_entity_id {
        None
    } else {
        let balance = economie.political_balance(fed.political_entity_id, &fed.currency).await?;
        Some(Funder { id: fed.political_entity_id, name: fed.name.clone(), balance })
    };
    Ok(Purse { balance, funder })
}

pub async fn purse(State(st): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Purse>> {
    let (issuer, fed) = known(&st, id).await?;
    Ok(Json(purse_of(&st, &issuer, &fed).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Funding {
    pub amount: i64,
    /// Chosen by who asks: the same one twice moves the money once.
    pub request_id: Uuid,
}

/// Its power sends it money of its own: nothing is created.
pub async fn fund(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>, Json(body): Json<Funding>) -> Result<(StatusCode, Json<Purse>)> {
    c.require_narration()?;
    if !(1..=MOST_CREDITS).contains(&body.amount) {
        return Err(AppError::BadRequest(format!("1 to {MOST_CREDITS} credits")));
    }
    let (issuer, fed) = known(&st, id).await?;
    if issuer.id == fed.political_entity_id {
        return Err(AppError::BadRequest("a power does not fund itself".into()));
    }
    st.clients
        .economie
        .fund(fed.political_entity_id, &issuer.issuer_type, issuer.id, body.amount, &fed.currency, &format!("usim:fund:{}", body.request_id), "usim:fund")
        .await
        .map_err(|e| match e.upstream_code() {
            Some(code) if INSUFFICIENT_FUNDS_CODES.contains(&code) => AppError::conflict("FUNDER_TOO_POOR", format!("{} has not that much", fed.name)),
            _ => e,
        })?;
    info!(to = %issuer.name, amount = body.amount, by = %c.label(), "issuer funded");
    Ok((StatusCode::CREATED, Json(purse_of(&st, &issuer, &fed).await?)))
}
