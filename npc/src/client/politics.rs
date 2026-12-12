//! The mayors universesimulator names, kept in office in `social` (population plan, lot 7).
//!
//! The simulator decides who is mayor (the sovereign power names, ARES); this client only makes
//! `social` agree: an embodied mayor becomes the head of its village's political entity, in the name
//! of the federation's entity, replacing a sitting NPC head (never a player's); a mayor who is not the
//! mayor any more (another was named, the post is vacant, the notable died) loses the office.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use reqwest::Method;
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    embodiment::{UsimApi, Wanted},
    service_http::ServiceHttp,
};
use crate::error::Result;

/// The post whose holder heads the village's political entity.
pub const MAYOR: &str = "mayor";

/// Pause before a failed call about one mayor is tried again.
const RETRY: Duration = Duration::from_secs(300);

/// A conflict means it already was so (already a member, already the head, not the head any more).
const ALREADY: &[u16] = &[409];

/// `social`'s routes for political heads, called with the client's service account.
pub struct SocialPolitics(ServiceHttp);

/// `body` with `key: by` when the acting entity is known (social refuses a null).
fn on_behalf(mut body: Value, key: &str, by: Option<Uuid>) -> Value {
    if let Some(by) = by {
        body[key] = json!(by);
    }
    body
}

impl SocialPolitics {
    pub fn new(http: ServiceHttp) -> Self {
        Self(http)
    }

    async fn post(&self, method: Method, path: &str, body: Value) -> Result<()> {
        self.0.send(method, path, Some(&body), ALREADY).await.map(|_| ())
    }

    /// Makes `npc` a member of `entity`, then its head, replacing a sitting NPC head.
    pub async fn appoint(&self, entity: Uuid, npc: Uuid, by: Option<Uuid>) -> Result<()> {
        self.post(Method::PUT, &format!("/api/internal/players/{npc}/politics"), json!({ "entityId": entity })).await?;
        let body = on_behalf(json!({ "playerId": npc, "replaceNpc": true }), "appointedBy", by);
        self.post(Method::POST, &format!("/api/internal/politics/{entity}/appoint-head"), body).await
    }

    /// Takes the head office from `npc`; nothing when it is not the head any more (a late call never
    /// removes a successor).
    pub async fn revoke(&self, entity: Uuid, npc: Uuid, by: Option<Uuid>) -> Result<()> {
        let body = on_behalf(json!({ "playerId": npc }), "revokedBy", by);
        self.post(Method::POST, &format!("/api/internal/politics/{entity}/revoke-head"), body).await
    }
}

/// `(notable, village, npc)`.
type Holder = (Uuid, Uuid, Uuid);

fn is_mayor(w: &Wanted) -> bool {
    w.post.as_deref() == Some(MAYOR) && w.state != "released"
}

/// Pure: the embodied mayors still to appoint; `done`: notables already in office.
pub fn to_appoint(wanted: &[Wanted], done: &HashSet<Uuid>) -> Vec<Holder> {
    wanted
        .iter()
        .filter(|w| is_mayor(w) && w.state == "embodied" && !done.contains(&w.notable_id))
        .filter_map(|w| Some((w.notable_id, w.village_id, w.npc_id?)))
        .collect()
}

/// Pure: the mayors in office who are not the mayor any more.
pub fn to_revoke(wanted: &[Wanted], in_office: &HashMap<Uuid, (Uuid, Uuid)>) -> Vec<Holder> {
    in_office
        .iter()
        .filter(|(notable, _)| !wanted.iter().any(|w| w.notable_id == **notable && is_mayor(w)))
        .map(|(notable, (village, npc))| (*notable, *village, *npc))
        .collect()
}

/// Who this client put in office, and when a failed call may be tried again.
pub struct MayorOffice {
    social: SocialPolitics,
    /// Notable -> (village, NPC).
    in_office: HashMap<Uuid, (Uuid, Uuid)>,
    retry_at: HashMap<Uuid, Instant>,
    /// Village -> (its entity, the federation's): they do not move.
    entities: HashMap<Uuid, (Uuid, Option<Uuid>)>,
}

impl MayorOffice {
    pub fn new(social: SocialPolitics) -> Self {
        Self { social, in_office: HashMap::new(), retry_at: HashMap::new(), entities: HashMap::new() }
    }

    async fn entities(&mut self, usim: &UsimApi, village: Uuid) -> Result<(Uuid, Option<Uuid>)> {
        if let Some(e) = self.entities.get(&village) {
            return Ok(*e);
        }
        let e = usim.political_entities(village).await?;
        self.entities.insert(village, e);
        Ok(e)
    }

    fn waiting(&self, notable: &Uuid, now: Instant) -> bool {
        self.retry_at.get(notable).is_some_and(|t| *t > now)
    }

    /// One round: takes the office back from those who lost the post, then gives it to the new mayors.
    pub async fn reconcile(&mut self, usim: &UsimApi, wanted: &[Wanted]) {
        let now = Instant::now();
        for (notable, village, npc) in to_revoke(wanted, &self.in_office) {
            if self.waiting(&notable, now) {
                continue;
            }
            match self.revoke(usim, village, npc).await {
                Ok(()) => {
                    info!(%notable, %village, %npc, "mayor no longer in office: head office taken back");
                    self.in_office.remove(&notable);
                    self.retry_at.remove(&notable);
                }
                Err(e) => {
                    warn!(%notable, %village, error = %e, "mayor not revoked; tried again later");
                    self.retry_at.insert(notable, now + RETRY);
                }
            }
        }
        for (notable, village, npc) in to_appoint(wanted, &self.in_office.keys().copied().collect()) {
            if self.waiting(&notable, now) {
                continue;
            }
            let (entity, by) = match self.entities(usim, village).await {
                Ok(e) => e,
                Err(e) => {
                    warn!(%notable, %village, error = %e, "no political entity for the village; tried again later");
                    self.retry_at.insert(notable, now + RETRY);
                    continue;
                }
            };
            match self.social.appoint(entity, npc, by).await {
                Ok(()) => {
                    info!(%notable, %village, %npc, "mayor in office in its village's political entity");
                    self.in_office.insert(notable, (village, npc));
                    self.retry_at.remove(&notable);
                }
                Err(e) => {
                    warn!(%notable, %village, error = %e, "mayor not appointed; tried again later");
                    self.retry_at.insert(notable, now + RETRY);
                }
            }
        }
    }

    async fn revoke(&mut self, usim: &UsimApi, village: Uuid, npc: Uuid) -> Result<()> {
        let (entity, by) = self.entities(usim, village).await?;
        self.social.revoke(entity, npc, by).await
    }

    /// The NPC of a released notable goes: if it heads its village's entity, the office is left vacant
    /// (nothing if it does not). Best effort: the NPC goes whatever social says.
    pub async fn released(&mut self, usim: &UsimApi, notable: Uuid, village: Uuid, npc: Uuid) {
        match self.revoke(usim, village, npc).await {
            Ok(()) => {
                self.in_office.remove(&notable);
            }
            Err(e) => warn!(%notable, error = %e, "head office not taken back from a released notable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: u128, state: &str, post: Option<&str>, npc: Option<u128>) -> Wanted {
        Wanted {
            notable_id: Uuid::from_u128(id),
            village_id: Uuid::from_u128(0xa),
            post: post.map(str::to_string),
            traits: json!({}),
            state: state.into(),
            npc_id: npc.map(Uuid::from_u128),
        }
    }

    #[test]
    fn only_an_embodied_mayor_not_yet_in_office_is_appointed() {
        let mayor = w(1, "embodied", Some(MAYOR), Some(9));
        let wanted =
            [mayor.clone(), w(2, "embodied", Some("merchant"), Some(8)), w(3, "arriving", Some(MAYOR), Some(7))];
        assert_eq!(
            to_appoint(&wanted, &HashSet::new()),
            vec![(mayor.notable_id, mayor.village_id, Uuid::from_u128(9))]
        );
        assert!(to_appoint(&wanted, &[Uuid::from_u128(1)].into()).is_empty());
    }

    #[test]
    fn a_mayor_who_lost_the_post_or_is_gone_is_revoked_and_the_current_one_is_not() {
        let in_office: HashMap<Uuid, (Uuid, Uuid)> =
            [(Uuid::from_u128(1), (Uuid::from_u128(0xa), Uuid::from_u128(9)))].into();
        assert!(to_revoke(&[w(1, "embodied", Some(MAYOR), Some(9))], &in_office).is_empty(), "still the mayor");
        assert_eq!(
            to_revoke(&[w(1, "embodied", None, Some(9))], &in_office).len(),
            1,
            "the post went to another or is vacant"
        );
        assert_eq!(to_revoke(&[w(1, "released", Some(MAYOR), None)], &in_office).len(), 1);
        assert_eq!(to_revoke(&[], &in_office).len(), 1, "no longer listed");
    }

    #[test]
    fn the_acting_power_is_sent_only_when_known() {
        let (npc, ares) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(on_behalf(json!({ "playerId": npc }), "appointedBy", None), json!({ "playerId": npc }));
        assert_eq!(
            on_behalf(json!({ "playerId": npc }), "revokedBy", Some(ares)),
            json!({ "playerId": npc, "revokedBy": ares })
        );
    }
}
