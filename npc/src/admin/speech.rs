//! The words and phrases no NPC may say: the admins' list, in force at once on the gateway.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::Caller,
    db,
    dialogue::normalize,
    error::{NpcError, Result},
    gateway::speech_filter::SpeechFilter,
    state::AppState,
};

/// An entry is a few words, not a text.
const MAX_WORDS: usize = 8;

pub async fn list(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::speech::list(st.mgr.pool()).await? })))
}

#[derive(Debug, Deserialize)]
pub struct Phrase {
    pub phrase: String,
}

/// Add a word or phrase (admin). It is kept without case or accents.
pub async fn add(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<Phrase>,
) -> Result<(StatusCode, Json<Value>)> {
    caller.require_admin()?;
    let phrase = normalize(&b.phrase);
    if phrase.is_empty() || phrase.split(' ').count() > MAX_WORDS {
        return Err(NpcError::BadRequest(format!("a word or a phrase of at most {MAX_WORDS} words")));
    }
    let Some(entry) = db::speech::add(st.mgr.pool(), &phrase, Some(&caller.label())).await? else {
        return Err(NpcError::Conflict(format!("'{phrase}' is already listed")));
    };
    SpeechFilter::reload(st.mgr.pool()).await?;
    // The phrase itself stays out of the events: who changed the list, and how.
    st.mgr.events().global("speech_blocklist", format!("entry added by {}", caller.label()), None);
    Ok((StatusCode::CREATED, Json(json!({ "entry": entry }))))
}

pub async fn remove(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    if !db::speech::remove(st.mgr.pool(), id).await? {
        return Err(NpcError::NotFound(format!("entry {id}")));
    }
    SpeechFilter::reload(st.mgr.pool()).await?;
    st.mgr.events().global("speech_blocklist", format!("entry removed by {}", caller.label()), None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Text {
    pub text: String,
}

/// Would an NPC be refused this text? To try the list before an NPC meets it.
pub async fn test(Json(b): Json<Text>) -> Json<Value> {
    Json(json!({ "blocked": SpeechFilter::global().blocks(&b.text) }))
}
