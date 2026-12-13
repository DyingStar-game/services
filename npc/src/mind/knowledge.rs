//! What an NPC knows of itself from the game's services, as a player would see
//! it in its own menus: its corporations, its friends, its money, what it owns
//! (`docs/NPC_CERVEAU.md`). Read through the gateway with the NPC's account,
//! kept in its state only; its model talks from it and its mind weighs it.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::utility::Inputs;
use crate::{
    gateway::{services::ServiceCall, skill::Desk},
    npc::state::NpcState,
};

pub const KEY: &str = "mind:knowledge";
/// Friends, requests, goods: at most this many of each.
const MAX_LIST: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Knowledge {
    pub corporations: Vec<String>,
    pub group: Option<String>,
    pub politics: Vec<String>,
    pub friends: Vec<Friend>,
    /// Friend requests it received, not answered yet.
    pub requests: Vec<FriendRequest>,
    /// Balance by currency.
    pub wallet: Vec<(String, i64)>,
    /// Goods it owns and can use: `(good type, quantity)`.
    pub goods: Vec<(String, i64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub npc: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FriendRequest {
    pub id: i64,
    pub from: String,
    pub name: String,
}

pub fn get(service: &str, path: &str) -> ServiceCall {
    ServiceCall {
        service: service.into(),
        method: "GET".into(),
        path: path.into(),
        query: Default::default(),
        body: None,
    }
}

async fn read(desk: &Desk, service: &str, path: &str) -> Option<Value> {
    match desk.ask(get(service, path)).await {
        Ok((200, body)) => Some(body),
        Ok((status, body)) => {
            tracing::debug!(service, path, status, body = %body.to_string().chars().take(160).collect::<String>(), "not known");
            None
        }
        Err(e) => {
            tracing::debug!(service, path, error = %e, "not known");
            None
        }
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Learn it all again; what a service does not give stays empty.
pub async fn learn(desk: &Desk) -> Knowledge {
    let mut k = Knowledge::default();
    if let Some(me) = read(desk, "social", "/api/me").await {
        let names = |key: &str| -> Vec<String> {
            me.get(key)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|x| text(x, "name")).take(MAX_LIST).collect())
                .unwrap_or_default()
        };
        k.corporations = names("corporations");
        k.politics = names("politics");
        k.group = me.get("group").filter(|g| !g.is_null()).map(|g| text(g, "name")).filter(|n| !n.is_empty());
    }
    if let Some(f) = read(desk, "social", "/api/friends").await {
        k.friends = f
            .get("items")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(MAX_LIST)
                    .map(|x| Friend {
                        id: text(x, "playerId"),
                        name: text(x, "displayName"),
                        online: matches!(x.get("status").and_then(Value::as_str), Some("online" | "in_mission")),
                        npc: x.get("entityType").and_then(Value::as_str) == Some("npc"),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    if let Some(r) = read(desk, "social", "/api/friends/requests").await {
        k.requests = r
            .get("incoming")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(MAX_LIST)
                    .filter_map(|x| {
                        let p = x.get("player")?;
                        Some(FriendRequest {
                            id: x.get("id")?.as_i64()?,
                            from: text(p, "playerId"),
                            name: text(p, "displayName"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    if let Some(w) = read(desk, "economie", "/api/me/wallet").await {
        k.wallet = w
            .get("accounts")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| Some((text(x, "currency"), x.get("balance")?.as_i64()?))).collect())
            .unwrap_or_default();
    }
    if let Some(i) = read(desk, "inventory", "/api/me/inventory").await {
        k.goods = i
            .get("stacks")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        let n = x.get("available").or_else(|| x.get("quantity"))?.as_i64()?;
                        (n > 0).then(|| (text(x, "goodType"), n))
                    })
                    .take(MAX_LIST)
                    .collect()
            })
            .unwrap_or_default();
    }
    k
}

pub fn store(state: &NpcState, k: &Knowledge) {
    if let Ok(v) = serde_json::to_value(k) {
        state.set(KEY, v);
    }
}

pub fn of(state: &NpcState) -> Option<Knowledge> {
    serde_json::from_value(state.get(KEY)?).ok()
}

const TALKS_PREFIX: &str = "mind:talks:";

/// One more exchange with `who`; returns the count.
pub fn count_talk(state: &NpcState, who: &str) -> u64 {
    let n = talks(state, who) + 1;
    state.set(format!("{TALKS_PREFIX}{who}"), serde_json::json!(n));
    n
}

/// Exchanges so far with `who` (since the client started).
pub fn talks(state: &NpcState, who: &str) -> u64 {
    state.get(&format!("{TALKS_PREFIX}{who}")).and_then(|v| v.as_u64()).unwrap_or(0)
}

/// Whether the NPC may become `who`'s friend. Either they asked through Social themselves, or the NPC
/// likes them enough (`offer_affinity`) to offer its own friendship; both need enough talks and affinity.
pub fn may_accept_friend(state: &NpcState, who: &str, min_talks: u32, min_affinity: i64, offer_affinity: i64) -> bool {
    let affinity = super::affinity::of(state, who);
    let asked = of(state).is_some_and(|k| k.requests.iter().any(|r| r.from == who));
    !is_friend(state, who)
        && affinity >= min_affinity
        && talks(state, who) >= u64::from(min_talks)
        && (asked || affinity >= offer_affinity)
}

pub fn is_friend(state: &NpcState, who: &str) -> bool {
    of(state).is_some_and(|k| k.friends.iter().any(|f| f.id == who))
}

/// A good's name as an input: `owns.ration_de_survie`.
fn input_name(good: &str) -> String {
    good.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// For its mind: `money` (credits) and `owns.<good>`.
pub fn inputs(k: &Knowledge) -> Inputs {
    let mut i = Inputs::new();
    let credits = k.wallet.iter().find(|(c, _)| c == "credits").map_or(0, |(_, b)| *b);
    i.insert("money".into(), credits as f64);
    for (g, n) in &k.goods {
        i.insert(format!("owns.{}", input_name(g)), *n as f64);
    }
    i
}

/// For its model: who it is with, what it has.
pub fn render(k: &Knowledge) -> String {
    let mut out = String::new();
    if !k.corporations.is_empty() {
        out.push_str(&format!("\nTa corporation : {}.", k.corporations.join(", ")));
    }
    if let Some(g) = &k.group {
        out.push_str(&format!("\nTon groupe : {g}."));
    }
    if !k.politics.is_empty() {
        out.push_str(&format!("\nTu fais partie de : {}.", k.politics.join(", ")));
    }
    if !k.friends.is_empty() {
        let names: Vec<String> = k
            .friends
            .iter()
            .map(|f| if f.online { format!("{} (en ligne)", f.name) } else { f.name.clone() })
            .collect();
        out.push_str(&format!("\nTes amis : {}.", names.join(", ")));
    }
    if !k.requests.is_empty() {
        let names: Vec<&str> = k.requests.iter().map(|r| r.name.as_str()).collect();
        out.push_str(&format!("\nDemandes d'amitié reçues : {}.", names.join(", ")));
    }
    if !k.wallet.is_empty() {
        let money: Vec<String> = k.wallet.iter().map(|(c, b)| format!("{b} {c}")).collect();
        out.push_str(&format!("\nTon argent : {}.", money.join(", ")));
    }
    if !k.goods.is_empty() {
        let goods: Vec<String> = k.goods.iter().map(|(g, n)| format!("{n} × {g}")).collect();
        out.push_str(&format!("\nCe que tu possèdes : {}.", goods.join(", ")));
    }
    out
}

/// What Social says of a player, for a first impression: `(reputation, sum of positive standing)`.
pub async fn stranger(desk: &Desk, who: &str) -> Option<(i64, i64)> {
    if who.is_empty() || !who.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let p = read(desk, "social", &format!("/api/profiles/{who}")).await?;
    let reputation = p.get("reputation").and_then(Value::as_i64).unwrap_or(0);
    let standing = p
        .get("standing")
        .and_then(Value::as_object)
        .map(|m| m.values().filter_map(Value::as_i64).filter(|n| *n > 0).sum())
        .unwrap_or(0);
    Some((reputation, standing))
}

/// Become friends with `who`: accept their request if there is one, else ask.
pub async fn befriend(desk: &Desk, state: &NpcState, who: &str) -> Result<(), String> {
    if is_friend(state, who) {
        return Ok(());
    }
    let pending = of(state).and_then(|k| k.requests.into_iter().find(|r| r.from == who));
    let call = match pending {
        Some(r) => ServiceCall {
            service: "social".into(),
            method: "POST".into(),
            path: format!("/api/friends/requests/{}/accept", r.id),
            query: Default::default(),
            body: None,
        },
        None => ServiceCall {
            service: "social".into(),
            method: "POST".into(),
            path: "/api/friends/requests".into(),
            query: Default::default(),
            body: Some(json!({ "playerId": who })),
        },
    };
    match desk.ask(call).await {
        Ok((s, _)) if (200..300).contains(&s) => Ok(()),
        Ok((s, body)) => Err(format!("social {s}: {}", body.to_string().chars().take(200).collect::<String>())),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k() -> Knowledge {
        Knowledge {
            corporations: vec!["Mines de Tarsis".into()],
            group: None,
            politics: vec![],
            friends: vec![Friend { id: "a".into(), name: "Alice".into(), online: true, npc: false }],
            requests: vec![FriendRequest { id: 7, from: "b".into(), name: "Bob".into() }],
            wallet: vec![("credits".into(), 42)],
            goods: vec![("Ration de survie".into(), 3)],
        }
    }

    #[test]
    fn what_it_knows_is_told_and_weighed() {
        let told = render(&k());
        for part in ["Mines de Tarsis", "Alice (en ligne)", "reçues : Bob", "42 credits", "3 × Ration de survie"] {
            assert!(told.contains(part), "{part} in {told}");
        }
        let i = inputs(&k());
        assert_eq!(i["money"], 42.0);
        assert_eq!(i["owns.ration_de_survie"], 3.0);
        let st = NpcState::new();
        store(&st, &k());
        assert!(is_friend(&st, "a") && !is_friend(&st, "b"));
    }

    /// An affinity already earned (the pacing is tested in `affinity`).
    fn set_affinity(st: &NpcState, who: &str, score: i64) {
        let e = crate::mind::affinity::Entry { score, ..Default::default() };
        crate::mind::affinity::restore(st, &std::collections::HashMap::from([(who.to_string(), e)]));
    }

    #[test]
    fn friendship_is_accepted_only_after_their_request_and_enough_talks() {
        let st = NpcState::new();
        store(&st, &k()); // « b » a une demande en attente, « c » non
        assert!(!may_accept_friend(&st, "b", 3, 0, 100), "pas encore d'échanges");
        for _ in 0..2 {
            count_talk(&st, "b");
        }
        assert!(!may_accept_friend(&st, "b", 3, 0, 100), "deux échanges sur trois");
        count_talk(&st, "b");
        assert!(may_accept_friend(&st, "b", 3, 0, 100));
        for _ in 0..9 {
            count_talk(&st, "c");
        }
        assert!(!may_accept_friend(&st, "c", 3, 0, 100), "sans demande, jamais : le PNJ ne propose pas");
        assert!(!may_accept_friend(&st, "a", 0, 0, 100), "déjà ami");
        set_affinity(&st, "c", 60);
        assert!(may_accept_friend(&st, "c", 3, 20, 60), "il aime assez « c » pour proposer lui-même");
        assert!(!may_accept_friend(&st, "c", 3, 20, 80), "pas assez pour proposer, et « c » n'a rien demandé");
        assert!(!may_accept_friend(&st, "b", 3, 20, 100), "assez d'échanges mais pas assez d'affinité");
        set_affinity(&st, "b", 20);
        assert!(may_accept_friend(&st, "b", 3, 20, 100));
    }
}
