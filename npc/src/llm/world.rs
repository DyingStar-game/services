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

/// The `items` of a list answer.
fn items(list: &Value) -> impl Iterator<Item = &Value> {
    list.get("items").and_then(Value::as_array).into_iter().flatten()
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The single village of a `GET /api/villages` answer that bears `name` (or its code), as the simulator
/// knows it. Two or none: `None`, a wrong village's shortages are worse than none.
fn village_named<'a>(villages: &'a Value, name: &str) -> Option<&'a Value> {
    let mut found = items(villages)
        .filter(|v| ["name", "code"].iter().any(|k| str_of(v, k).is_some_and(|n| n.eq_ignore_ascii_case(name))));
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// A resource of a `GET /api/resources` answer, by id.
fn resource<'a>(resources: &'a Value, id: &str) -> Option<&'a Value> {
    items(resources).find(|r| str_of(r, "id") == Some(id))
}

/// Its name as a player reads it: French when there is one.
fn resource_name(r: &Value) -> Option<String> {
    let n = str_of(r, "nameFr").or_else(|| str_of(r, "name"))?;
    Some(super::validate::sanitize_text(n)).filter(|n| !n.is_empty())
}

/// "de eau" -> "d'eau".
fn de(name: &str) -> String {
    let vowel = name.chars().next().is_some_and(|c| "aeiouyhàâéèêîôû".contains(c.to_ascii_lowercase()));
    if vowel {
        format!("d'{name}")
    } else {
        format!("de {name}")
    }
}

/// Shortages told at most, and prices.
const MAX_SHORTAGES: usize = 3;
const MAX_PRICES: usize = 2;
/// A price is told when it is this far from the base price: a quarter more, a fifth less.
const DEAR: f64 = 1.25;
const CHEAP: f64 = 0.8;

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
            let name = resource_name(resource(resources, str_of(s, "resourceId")?)?)?;
            (min > 0 && q < min).then_some((q as f64 / min as f64, name, q))
        })
        .collect();
    short.sort_by(|a, b| a.0.total_cmp(&b.0));
    short
        .into_iter()
        .take(MAX_SHORTAGES)
        .map(|(_, name, q)| {
            if q <= 0 {
                format!("le village n'a plus {}", de(&name))
            } else {
                format!("le village manque {}", de(&name))
            }
        })
        .collect()
}

/// The prices far from the usual one, the furthest first. They hold for the federation, not the village.
pub fn price_lines(prices: &Value, resources: &Value) -> Vec<String> {
    let mut off: Vec<(f64, String)> = items(prices)
        .filter_map(|p| {
            let r = resource(resources, str_of(p, "resourceId")?)?;
            let base = r.get("basePrice")?.as_f64().filter(|b| *b > 0.0)?;
            let ratio = p.get("unitPrice")?.as_f64()? / base;
            (ratio >= DEAR || ratio <= CHEAP).then_some((ratio, resource_name(r)?))
        })
        .collect();
    off.sort_by(|a, b| (b.0 - 1.0).abs().total_cmp(&(a.0 - 1.0).abs()));
    off.into_iter()
        .take(MAX_PRICES)
        .map(|(r, n)| {
            let pct = ((r - 1.0).abs() * 100.0).round();
            let way = if r > 1.0 { "plus cher" } else { "moins cher" };
            format!("{n} se paie en ce moment {pct:.0} % {way} que d'habitude")
        })
        .collect()
}

/// A service's answer, or `None` when it does not answer well: its facts are then simply absent.
async fn read(desk: &Desk, call: crate::gateway::services::ServiceCall) -> Option<Value> {
    match desk.ask(call).await {
        Ok((200, b)) => Some(b),
        _ => None,
    }
}

async fn weather_facts(desk: &Desk, body: &str, (lon, lat): (f64, f64)) -> Vec<String> {
    let mut call = get("weather", &format!("/api/v1/{body}/point"));
    call.query.insert("lon".into(), format!("{lon:.4}"));
    call.query.insert("lat".into(), format!("{lat:.4}"));
    read(desk, call).await.map(|b| weather_lines(&b)).unwrap_or_default()
}

async fn economy_facts(desk: &Desk, village: &str) -> Vec<String> {
    let sim = |path: &str| read(desk, get("universesimulator", path));
    let Some(resources) = sim("/api/resources").await else { return Vec::new() };
    let mut out = sim("/api/villages").await.map(|v| shortage_lines(&v, &resources, village)).unwrap_or_default();
    out.extend(sim("/api/prices").await.map(|p| price_lines(&p, &resources)).unwrap_or_default());
    out
}

async fn mission_facts(desk: &Desk) -> Vec<String> {
    let mut call = get("mission", "/api/missions");
    call.query.insert("status".into(), "available".into());
    call.query.insert("limit".into(), MAX_FACTS.to_string());
    read(desk, call).await.map(|b| mission_lines(&b)).unwrap_or_default()
}

/// Where the character is, for the facts that depend on it.
#[derive(Debug, Default, Clone, Copy)]
pub struct Here<'a> {
    /// The body's name in the weather service and the position (lon, lat), when both are known.
    pub weather: Option<(&'a str, (f64, f64))>,
    /// The name of the village the character stands in.
    pub village: Option<&'a str>,
}

/// Ask the services; what one does not answer is simply absent.
pub async fn fetch(desk: &Desk, here: Here<'_>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((body, at)) = here.weather {
        out.extend(weather_facts(desk, body, at).await);
    }
    if let Some(village) = here.village {
        out.extend(economy_facts(desk, village).await);
    }
    out.extend(mission_facts(desk).await);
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
        v["items"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "MINE NORD", "stocks": [{ "resourceId": "r1", "quantity": 0, "minThreshold": 5 }] }));
        assert!(shortage_lines(&v, &r, "Mine Nord").is_empty(), "two villages bear the name");
    }

    #[test]
    fn only_prices_far_from_the_usual_are_told() {
        let (_, r, p) = sim();
        assert_eq!(
            price_lines(&p, &r),
            vec![
                "eau se paie en ce moment 50 % plus cher que d'habitude",
                "carburant se paie en ce moment 30 % moins cher que d'habitude"
            ]
        );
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
            [
                "une mission est ouverte : « Livrer de l'eau à Verdelune »",
                "une mission est ouverte : « \" Escorte \" »"
            ]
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
            [
                "il fait environ 17 °C",
                "une tempête de poussière réduit la visibilité à 450 m",
                "le vent souffle fort (21 m/s)",
                "il pleut"
            ]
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
