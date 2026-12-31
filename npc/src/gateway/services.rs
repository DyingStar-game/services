//! The game's services for a client's NPC (Social, Économie, Inventaire,
//! Marché, Missions): the gateway calls them with the NPC's own account, as the
//! game's client would for a player, on a closed list of player routes, within
//! what the client's token grants. Relay and control only: nothing is kept.

use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::keycloak::TokenManager;

/// Longest answer handed back to a client.
pub const MAX_BODY: usize = 64 * 1024;
/// Longest body a client may send.
pub const MAX_REQUEST: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    /// Read, and act (send a friend request, block…).
    Write,
}

/// What a token grants, by service (`social`, `economie`, `inventory`,
/// `market`, `mission`, `weather`).
pub type Grants = BTreeMap<String, Access>;

pub const SERVICES: [&str; 7] =
    ["social", "economie", "inventory", "market", "mission", "weather", "universesimulator"];

/// Every service, to act in: the cluster client's token.
pub fn all() -> Grants {
    SERVICES.iter().map(|s| (s.to_string(), Access::Write)).collect()
}

/// A call to a service, as a client asks for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceCall {
    pub service: String,
    /// `GET`, `POST`, `DELETE`.
    pub method: String,
    /// The route, without the query: `/api/friends/requests/{id}/accept`.
    pub path: String,
    #[serde(default)]
    pub query: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<Value>,
}

/// `(service, method, route, writes)`: `{}` is one segment (an id).
const ROUTES: &[(&str, &str, &str, bool)] = &[
    // Who it is, whom it knows.
    ("social", "GET", "/api/me", false),
    ("social", "GET", "/api/me/corporations", false),
    ("social", "GET", "/api/me/groups", false),
    ("social", "GET", "/api/me/politics", false),
    ("social", "GET", "/api/me/reputation", false),
    ("social", "GET", "/api/profiles", false),
    ("social", "GET", "/api/profiles/{}", false),
    ("social", "GET", "/api/friends", false),
    ("social", "GET", "/api/friends/online", false),
    ("social", "GET", "/api/friends/suggestions", false),
    ("social", "GET", "/api/friends/requests", false),
    ("social", "GET", "/api/blocks", false),
    ("social", "GET", "/api/corporations/{}", false),
    // Its relations.
    ("social", "POST", "/api/friends/requests", true),
    ("social", "POST", "/api/friends/requests/{}/accept", true),
    ("social", "POST", "/api/friends/requests/{}/decline", true),
    ("social", "DELETE", "/api/friends/{}", true),
    ("social", "POST", "/api/blocks", true),
    ("social", "DELETE", "/api/blocks/{}", true),
    // What it has.
    ("economie", "GET", "/api/me/wallet", false),
    // Donner de son argent, comme un joueur (borné côté PNJ par `llm.pay_max`).
    ("economie", "POST", "/api/transfers", true),
    ("inventory", "GET", "/api/me/inventory", false),
    ("market", "GET", "/api/market/catalog", false),
    ("mission", "GET", "/api/missions", false),
    ("mission", "GET", "/api/me/missions", false),
    // The weather where it stands: a pure function of the body, the place and the time.
    ("weather", "GET", "/api/v1/{}/point", false),
    // The village's state (shortages), the names of resources and their price: as a player reads them.
    ("universesimulator", "GET", "/api/villages", false),
    ("universesimulator", "GET", "/api/resources", false),
    ("universesimulator", "GET", "/api/prices", false),
];

fn segment_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The route a call takes, if a client may take it: `Ok(writes)`.
pub fn route(call: &ServiceCall, grants: &Grants) -> Result<bool, String> {
    let method = call.method.to_ascii_uppercase();
    let path: Vec<&str> = call.path.split('/').collect();
    let found = ROUTES.iter().find(|(s, m, pattern, _)| {
        let p: Vec<&str> = pattern.split('/').collect();
        *s == call.service
            && *m == method
            && p.len() == path.len()
            && p.iter().zip(&path).all(|(a, b)| if *a == "{}" { segment_ok(b) } else { a == b })
    });
    let Some(&(_, _, _, writes)) = found else { return Err(format!("{} {} is not open to NPCs", method, call.path)) };
    match grants.get(&call.service) {
        None => Err(format!("{} is not granted to this token", call.service)),
        Some(Access::Read) if writes => Err(format!("{} is granted read only", call.service)),
        Some(_) => Ok(writes),
    }
}

/// Where each service answers.
pub struct Relay {
    http: reqwest::Client,
    bases: BTreeMap<String, String>,
    tokens: Arc<TokenManager>,
}

impl Relay {
    pub fn new(http: reqwest::Client, bases: BTreeMap<String, String>, tokens: Arc<TokenManager>) -> Self {
        let bases = bases.into_iter().filter(|(_, u)| !u.is_empty()).collect();
        Self { http, bases, tokens }
    }

    /// Call the service as NPC `id`: `(status, body)`.
    pub async fn call(
        &self,
        id: Uuid,
        login: &str,
        call: &ServiceCall,
        grants: &Grants,
    ) -> Result<(u16, Value), String> {
        route(call, grants)?;
        let base = self
            .bases
            .get(&call.service)
            .ok_or_else(|| format!("{} is not reachable from the gateway", call.service))?;
        if call.query.len() > 8 || call.query.iter().any(|(k, v)| k.len() > 32 || v.len() > 200) {
            return Err("query too large".into());
        }
        if call.body.as_ref().is_some_and(|b| b.to_string().len() > MAX_REQUEST) {
            return Err("body too large".into());
        }
        let token = self.tokens.token_for(id, login).await.map_err(|e| e.to_string())?;
        let method =
            reqwest::Method::from_bytes(call.method.to_ascii_uppercase().as_bytes()).map_err(|e| e.to_string())?;
        let mut req = self.http.request(method, format!("{base}{}", call.path)).bearer_auth(token).query(&call.query);
        if let Some(b) = &call.body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|e| format!("{}: {e}", call.service))?;
        let status = res.status().as_u16();
        let bytes = res.bytes().await.map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BODY {
            return Err(format!("{} answered more than {MAX_BODY} bytes", call.service));
        }
        let body =
            serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
        Ok((status, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(service: &str, method: &str, path: &str) -> ServiceCall {
        ServiceCall {
            service: service.into(),
            method: method.into(),
            path: path.into(),
            query: Default::default(),
            body: None,
        }
    }

    #[test]
    fn the_simulator_is_only_read() {
        assert_eq!(route(&call("universesimulator", "GET", "/api/villages"), &all()), Ok(false));
        assert!(route(&call("universesimulator", "PUT", "/api/internal/population/presence"), &all()).is_err());
        assert!(route(&call("universesimulator", "GET", "/api/admin/dashboard"), &all()).is_err());
    }

    #[test]
    fn the_weather_is_read_at_a_point_and_nothing_else() {
        assert_eq!(route(&call("weather", "GET", "/api/v1/SandBox/point"), &all()), Ok(false));
        assert!(route(&call("weather", "GET", "/api/v1/SandBox/fields"), &all()).is_err());
        assert!(route(&call("weather", "POST", "/api/v1/SandBox/point"), &all()).is_err());
    }

    #[test]
    fn only_player_routes_within_the_grant() {
        let read: Grants = [("social".to_string(), Access::Read)].into();
        let write: Grants = [("social".to_string(), Access::Write)].into();
        assert_eq!(route(&call("social", "get", "/api/friends"), &read), Ok(false));
        assert!(route(&call("social", "POST", "/api/friends/requests/ab-12/accept"), &read).is_err(), "read only");
        assert_eq!(route(&call("social", "POST", "/api/friends/requests/ab-12/accept"), &write), Ok(true));
        assert!(
            route(&call("social", "POST", "/api/friends/requests/../../admin/accept"), &write).is_err(),
            "one clean segment"
        );
        assert!(route(&call("social", "GET", "/api/internal/players"), &write).is_err(), "not a player route");
        assert!(route(&call("economie", "GET", "/api/me/wallet"), &write).is_err(), "not granted");
        assert_eq!(route(&call("economie", "GET", "/api/me/wallet"), &all()), Ok(false));
        assert_eq!(route(&call("economie", "POST", "/api/transfers"), &all()), Ok(true), "its own money, as a player");
        let read: Grants = [("economie".to_string(), Access::Read)].into();
        assert!(route(&call("economie", "POST", "/api/transfers"), &read).is_err(), "a read grant moves no money");
    }
}
