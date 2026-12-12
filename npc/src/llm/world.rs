//! What is going on around the character, from the game's services, as a few short facts
//! (`DyingStar-LLM-recommandations.md` R16): the open missions today. Read through the gateway's
//! relay with the NPC's own account, kept a few minutes so the services are not asked on every
//! phrase, given to the model as data like the lore.

use std::{sync::Mutex, time::Duration};

use serde_json::Value;

use crate::{gateway::skill::Desk, mind::knowledge::get};

/// How long the facts are kept before the services are asked again.
pub const REFRESH: Duration = Duration::from_secs(300);
/// Facts kept, newest first.
const MAX_FACTS: usize = 5;

/// The open missions of a `GET /api/missions` answer, as lines.
pub fn mission_lines(body: &Value) -> Vec<String> {
    body.get("missions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("title").and_then(Value::as_str))
                .map(super::validate::sanitize_text)
                .filter(|t| !t.is_empty())
                .take(MAX_FACTS)
                .map(|t| format!("une mission est ouverte : « {} »", t.replace(['«', '»'], "\"")))
                .collect()
        })
        .unwrap_or_default()
}

/// Ask the services; what one does not answer is simply absent.
pub async fn fetch(desk: &Desk) -> Vec<String> {
    let mut call = get("mission", "/api/missions");
    call.query.insert("status".into(), "available".into());
    call.query.insert("limit".into(), MAX_FACTS.to_string());
    match desk.ask(call).await {
        Ok((200, body)) => mission_lines(&body),
        _ => Vec::new(),
    }
}

/// The facts of one character, with the moment they were read.
#[derive(Default)]
pub struct Cache(Mutex<Option<(std::time::Instant, Vec<String>)>>);

impl Cache {
    /// The facts if they are fresh.
    pub fn fresh(&self) -> Option<Vec<String>> {
        self.0.lock().unwrap().as_ref().filter(|(at, _)| at.elapsed() < REFRESH).map(|(_, f)| f.clone())
    }

    pub fn set(&self, facts: Vec<String>) {
        *self.0.lock().unwrap() = Some((std::time::Instant::now(), facts));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn open_missions_become_short_clean_facts() {
        let body = json!({ "missions": [
            { "title": "Livrer de l'eau\nà Verdelune" },
            { "title": "" },
            { "title": "« Escorte »" },
            { "id": "sans titre" },
        ]});
        assert_eq!(
            mission_lines(&body),
            ["une mission est ouverte : « Livrer de l'eau à Verdelune »", "une mission est ouverte : « \" Escorte \" »"]
        );
        assert!(mission_lines(&json!({})).is_empty());
    }

    #[test]
    fn facts_are_kept_until_they_age() {
        let c = Cache::default();
        assert!(c.fresh().is_none());
        c.set(vec!["x".into()]);
        assert_eq!(c.fresh(), Some(vec!["x".into()]));
        c.0.lock().unwrap().as_mut().unwrap().0 -= REFRESH + Duration::from_secs(1);
        assert!(c.fresh().is_none());
    }
}
