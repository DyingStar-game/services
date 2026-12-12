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

/// The single village of a `GET /api/villages` answer that bears `name` (or its code), as the simulator
/// knows it. Two or none: `None`, a wrong village's shortages are worse than none.
fn village_named<'a>(villages: &'a Value, name: &str) -> Option<&'a Value> {
    let mut found = villages.get("items")?.as_array()?.iter().filter(|v| {
        ["name", "code"].iter().any(|k| v.get(k).and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(name)))
    });
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

fn resource_name(resources: &Value, id: &str) -> Option<String> {
    let r = resources.get("items")?.as_array()?.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(id))?;
    let n = r.get("nameFr").and_then(Value::as_str).or_else(|| r.get("name").and_then(Value::as_str))?;
    Some(super::validate::sanitize_text(n)).filter(|n| !n.is_empty())
}

/// "de eau" -> "d'eau".
fn de(name: &str) -> String {
    let vowel = name.chars().next().is_some_and(|c| "aeiouyhàâéèêîôû".contains(c.to_ascii_lowercase()));
    if vowel { format!("d'{name}") } else { format!("de {name}") }
}

/// What the village is short of (stock under the minimum its policy sets), the worst first.
pub fn shortage_lines(villages: &Value, resources: &Value, village: &str) -> Vec<String> {
    let Some(v) = village_named(villages, village) else { return Vec::new() };
    let mut short: Vec<(f64, String, i64)> = v
        .get("stocks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let (q, min) = (s.get("quantity")?.as_i64()?, s.get("minThreshold")?.as_i64()?);
            let id = s.get("resourceId")?.as_str()?.to_string();
            (min > 0 && q < min).then_some((q as f64 / min as f64, id, q))
        })
        .collect();
    short.sort_by(|a, b| a.0.total_cmp(&b.0));
    short
        .into_iter()
        .filter_map(|(_, id, q)| Some((resource_name(resources, &id)?, q)))
        .take(3)
        .map(|(name, q)| if q <= 0 { format!("le village n'a plus {}", de(&name)) } else { format!("le village manque {}", de(&name)) })
        .collect()
}

/// The prices far from the usual one (a quarter more, or a fifth less than the base price), the furthest first.
pub fn price_lines(prices: &Value, resources: &Value) -> Vec<String> {
    let mut off: Vec<(f64, String)> = prices
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p.get("resourceId")?.as_str()?;
            let unit = p.get("unitPrice")?.as_f64()?;
            let base = resources.get("items")?.as_array()?.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(id))?.get("basePrice")?.as_f64()?;
            let ratio = unit / base;
            (base > 0.0 && (ratio >= 1.25 || ratio <= 0.8)).then_some((ratio, resource_name(resources, id).unwrap_or_default()))
        })
        .filter(|(_, n)| !n.is_empty())
        .collect();
    off.sort_by(|a, b| (b.0 - 1.0).abs().total_cmp(&(a.0 - 1.0).abs()));
    off.into_iter()
        .take(2)
        .map(|(r, n)| {
            let pct = ((r - 1.0).abs() * 100.0).round();
            if r > 1.0 { format!("{n} se paie en ce moment {pct:.0} % plus cher que d'habitude") } else { format!("{n} se paie en ce moment {pct:.0} % moins cher que d'habitude") }
        })
        .collect()
}

/// Ask the services; what one does not answer is simply absent.
/// `weather`: the body's name in the weather service and where the character stands (lon, lat),
/// when both are known.
pub async fn fetch(desk: &Desk, weather: Option<(&str, (f64, f64))>, village: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((body, (lon, lat))) = weather {
        let mut call = get("weather", &format!("/api/v1/{body}/point"));
        call.query.insert("lon".into(), format!("{lon:.4}"));
        call.query.insert("lat".into(), format!("{lat:.4}"));
        if let Ok((200, b)) = desk.ask(call).await {
            out.extend(weather_lines(&b));
        }
    }
    if let Some(village) = village {
        let (villages, resources) = (desk.ask(get("universesimulator", "/api/villages")).await, desk.ask(get("universesimulator", "/api/resources")).await);
        if let (Ok((200, villages)), Ok((200, resources))) = (villages, resources) {
            out.extend(shortage_lines(&villages, &resources, village));
            if let Ok((200, prices)) = desk.ask(get("universesimulator", "/api/prices")).await {
                out.extend(price_lines(&prices, &resources));
            }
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

    fn sim() -> (Value, Value, Value) {
        let villages = json!({ "items": [
            { "name": "Mine Nord", "code": "mn", "stocks": [
                { "resourceId": "r1", "quantity": 0, "minThreshold": 100 },
                { "resourceId": "r2", "quantity": 30, "minThreshold": 100 },
                { "resourceId": "r3", "quantity": 500, "minThreshold": 100 },
                { "resourceId": "r4", "quantity": 10, "minThreshold": null } ] },
            { "name": "Mine Sud", "code": "ms", "stocks": [] } ] });
        let resources = json!({ "items": [
            { "id": "r1", "name": "water", "nameFr": "eau", "basePrice": 10.0 },
            { "id": "r2", "name": "ore", "nameFr": null, "basePrice": 10.0 },
            { "id": "r3", "name": "fuel", "nameFr": "carburant", "basePrice": 10.0 } ] });
        let prices = json!({ "items": [
            { "resourceId": "r1", "unitPrice": 15.0 }, { "resourceId": "r2", "unitPrice": 10.5 }, { "resourceId": "r3", "unitPrice": 7.0 } ] });
        (villages, resources, prices)
    }

    #[test]
    fn shortages_are_only_what_is_under_the_policys_minimum_worst_first() {
        let (v, r, _) = sim();
        assert_eq!(shortage_lines(&v, &r, "mine nord"), vec!["le village n'a plus d'eau", "le village manque d'ore"]);
        assert!(shortage_lines(&v, &r, "Mine Sud").is_empty());
    }

    #[test]
    fn an_unknown_or_ambiguous_village_gets_no_shortage() {
        let (mut v, r, _) = sim();
        assert!(shortage_lines(&v, &r, "Ailleurs").is_empty());
        v["items"].as_array_mut().unwrap().push(json!({ "name": "MINE NORD", "stocks": [{ "resourceId": "r1", "quantity": 0, "minThreshold": 5 }] }));
        assert!(shortage_lines(&v, &r, "Mine Nord").is_empty(), "two villages bear the name");
    }

    #[test]
    fn only_prices_far_from_the_usual_are_told() {
        let (_, r, p) = sim();
        assert_eq!(price_lines(&p, &r), vec!["eau se paie en ce moment 50 % plus cher que d'habitude", "carburant se paie en ce moment 30 % moins cher que d'habitude"]);
    }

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
