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

/// The weather of a `/api/v1/{body}/point` answer, as lines: only what a person standing there
/// would notice (the thresholds are physical: a gale, a storm that hides the horizon, rain).
pub fn weather_lines(body: &Value) -> Vec<String> {
    let Some(s) = body.get("sample") else { return Vec::new() };
    let n = |k: &str| s.get(k).and_then(Value::as_f64);
    let mut out = Vec::new();
    if let Some(k) = n("temperature_k") {
        out.push(format!("il fait environ {:.0} °C", k - 273.15));
    }
    if n("visibility_m").is_some_and(|v| v < 2_000.0) {
        out.push(format!("une tempête de poussière réduit la visibilité à {:.0} m", n("visibility_m").unwrap_or(0.0)));
    }
    if n("wind_speed_m_s").is_some_and(|w| w >= 12.0) {
        out.push(format!("le vent souffle fort ({:.0} m/s)", n("wind_speed_m_s").unwrap_or(0.0)));
    }
    if n("precipitation_mm_h").is_some_and(|p| p >= 0.1) {
        out.push("il pleut".into());
    }
    out
}

/// Ask the services; what one does not answer is simply absent.
/// `weather`: the body's name in the weather service and where the character stands (lon, lat),
/// when both are known.
pub async fn fetch(desk: &Desk, weather: Option<(&str, (f64, f64))>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((body, (lon, lat))) = weather {
        let mut call = get("weather", &format!("/api/v1/{body}/point"));
        call.query.insert("lon".into(), format!("{lon:.4}"));
        call.query.insert("lat".into(), format!("{lat:.4}"));
        if let Ok((200, b)) = desk.ask(call).await {
            out.extend(weather_lines(&b));
        }
    }
    let mut call = get("mission", "/api/missions");
    call.query.insert("status".into(), "available".into());
    call.query.insert("limit".into(), MAX_FACTS.to_string());
    if let Ok((200, body)) = desk.ask(call).await {
        out.extend(mission_lines(&body));
    }
    out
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
    fn the_weather_says_only_what_a_person_there_would_notice() {
        let calm = json!({ "sample": { "temperature_k": 263.15, "visibility_m": 1e9, "wind_speed_m_s": 3.0, "precipitation_mm_h": 0.0 } });
        assert_eq!(weather_lines(&calm), ["il fait environ -10 °C"]);
        let storm = json!({ "sample": { "temperature_k": 290.15, "visibility_m": 450.0, "wind_speed_m_s": 21.0, "precipitation_mm_h": 2.0 } });
        assert_eq!(
            weather_lines(&storm),
            ["il fait environ 17 °C", "une tempête de poussière réduit la visibilité à 450 m", "le vent souffle fort (21 m/s)", "il pleut"]
        );
        assert!(weather_lines(&json!({})).is_empty());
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
