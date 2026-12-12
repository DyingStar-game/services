//! The notables of universesimulator the game should have a body for (the holders of a post: mayor, merchant),
//! embodied by NPCs of this client (population plan, lot 7). The client reads what is wanted, declares an NPC
//! for each notable that has none, plays it on a definition built from the notable's traits, and says how far
//! it is. The gateway holds no data: this client is the one that talks to universesimulator.
//!
//! The NPC keeps the name it was declared with, and the notable takes its face (universesimulator sets the
//! notable's `appearance_uuid` to the NPC's id when it is embodied). A notable that is no longer wanted (died)
//! has its NPC released.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::json;
use tracing::{info, warn};
use uuid::Uuid;

use super::{definition::Definition, manage::Manager, store::Store};
use crate::{
    error::{NpcError, Result},
    keycloak::service_token::ServiceToken,
};

/// What an NPC is kept under in the store while it embodies a notable: `notable:<uuid>`.
pub const KEY_PREFIX: &str = "notable:";

/// Where universesimulator is, and the service account this client reads it with (`NPC_USIM_*`).
#[derive(Debug, Clone)]
pub struct UsimConfig {
    pub url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    /// The social service (`NPC_SOCIAL_URL`), to appoint a mayor to its village's political entity;
    /// `None` = mayors are embodied but not appointed.
    pub social_url: Option<String>,
}

/// An embodiment as universesimulator lists it.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    pub notable_id: Uuid,
    pub village_id: Uuid,
    pub post: Option<String>,
    pub traits: serde_json::Value,
    pub state: String,
    pub npc_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Items {
    items: Vec<Wanted>,
}

/// What a round has to do about the notables, given what is linked.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Declare an NPC for this notable and link them.
    Declare(Uuid),
    /// The NPC exists: say so (`arriving`).
    ReportArriving { notable: Uuid, npc: Uuid },
    /// The NPC is in game: say so (`embodied`).
    ReportEmbodied { notable: Uuid, npc: Uuid },
    /// The notable is released: let its NPC go, forget the link.
    Release { notable: Uuid, npc: Uuid },
    /// The linked NPC is gone from the token: forget the link, the notable is asked for again.
    Forget { notable: Uuid },
}

/// Pure: what to do now. `links`: notable -> NPC kept in the store; `held`: the token's NPCs; `playing`: those in game.
pub fn plan(wanted: &[Wanted], links: &HashMap<Uuid, Uuid>, held: &HashSet<Uuid>, playing: &HashSet<Uuid>) -> Vec<Step> {
    let mut steps = Vec::new();
    for w in wanted {
        let link = links.get(&w.notable_id).copied();
        match (w.state.as_str(), link) {
            ("released", Some(npc)) => steps.push(Step::Release { notable: w.notable_id, npc }),
            ("released", None) => {}
            (_, Some(npc)) if !held.contains(&npc) => steps.push(Step::Forget { notable: w.notable_id }),
            ("requested", None) => steps.push(Step::Declare(w.notable_id)),
            ("requested", Some(npc)) => steps.push(Step::ReportArriving { notable: w.notable_id, npc }),
            ("arriving", Some(npc)) if playing.contains(&npc) => steps.push(Step::ReportEmbodied { notable: w.notable_id, npc }),
            // Arriving without a link (the store was lost): the NPC cannot be found again, ask for another.
            ("arriving" | "embodied", None) => steps.push(Step::Declare(w.notable_id)),
            _ => {}
        }
    }
    steps
}

/// The definition an embodying NPC is played with: a villager's mind, the notable's character as its traits.
/// `mind`: the mind to use when the client has one (`config/minds/villager.yaml`).
pub fn definition_of(w: &Wanted, npc: Uuid, mind: Option<&str>) -> Result<Definition> {
    let character = w.traits.get("character").and_then(|c| c.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0);
    let name = w.post.clone().unwrap_or_else(|| "notable".into());
    let mut yaml = format!(
        "format_version: 1\nnpc: \"{npc}\"\nname: \"{name}\"\naction_profile: [detect_player_and_greet, take_a_walk]\n\
         traits: {{ sociable: {character:.2}, calm: {:.2} }}\ntake_a_walk: {{ radius_m: 15, pause_s: 20, max_distance_m: 40 }}\n",
        1.0 - character
    );
    if let Some(m) = mind {
        yaml.push_str(&format!("mind: {m}\n"));
    }
    Definition::parse_as(&yaml, &format!("{KEY_PREFIX}{}", w.notable_id))
}

pub struct UsimApi {
    http: reqwest::Client,
    base: String,
    token: ServiceToken,
    social: Option<String>,
}

impl UsimApi {
    pub fn new(cfg: &UsimConfig) -> Self {
        let http = reqwest::Client::new();
        Self {
            token: ServiceToken::new(http.clone(), cfg.token_url.clone(), cfg.client_id.clone(), cfg.client_secret.clone()),
            http,
            base: cfg.url.trim_end_matches('/').to_string(),
            social: cfg.social_url.as_ref().map(|u| u.trim_end_matches('/').to_string()).filter(|u| !u.is_empty()),
        }
    }

    pub async fn list(&self) -> Result<Vec<Wanted>> {
        let res = self
            .http
            .get(format!("{}/api/internal/population/embodiments", self.base))
            .bearer_auth(self.token.bearer().await?)
            .send()
            .await
            .map_err(|e| NpcError::upstream("universesimulator", 0, e.to_string()))?;
        if !res.status().is_success() {
            return Err(NpcError::upstream("universesimulator", res.status().as_u16(), "embodiments refused"));
        }
        Ok(res.json::<Items>().await.map_err(|e| NpcError::upstream("universesimulator", 0, e.to_string()))?.items)
    }

    async fn get_json(&self, path: &str) -> Result<serde_json::Value> {
        let res = self
            .http
            .get(format!("{}{path}", self.base))
            .bearer_auth(self.token.bearer().await?)
            .send()
            .await
            .map_err(|e| NpcError::upstream("universesimulator", 0, e.to_string()))?;
        if !res.status().is_success() {
            return Err(NpcError::upstream("universesimulator", res.status().as_u16(), format!("{path} refused")));
        }
        res.json().await.map_err(|e| NpcError::upstream("universesimulator", 0, e.to_string()))
    }

    /// The political entity of a village (its commune in social) and the one of its federation (ARES, which names its mayors).
    async fn political_entities(&self, village: Uuid) -> Result<(Uuid, Option<Uuid>)> {
        let id = |v: &serde_json::Value, p: &str| v.pointer(p).and_then(|e| e.as_str()).and_then(|e| e.parse::<Uuid>().ok());
        let v = self.get_json(&format!("/api/internal/villages/{village}")).await?;
        let commune = id(&v, "/village/politicalEntityId")
            .ok_or_else(|| NpcError::upstream("universesimulator", 0, format!("village {village} has no political entity")))?;
        let federation = id(&v, "/village/federationId");
        let sovereign = match federation {
            // Not fatal: without it the mayor is still named, only the journal does not say by whom.
            Some(f) => self.get_json("/api/internal/federations").await.ok().and_then(|l| {
                l.get("items")?.as_array()?.iter().find(|x| id(x, "/id") == Some(f)).and_then(|x| id(x, "/politicalEntityId"))
            }),
            None => None,
        };
        Ok((commune, sovereign))
    }

    /// Makes `npc` a member of the village's entity, then its head if the office is vacant.
    /// `Ok` also when it already was so (a conflict).
    pub async fn appoint_head(&self, village: Uuid, npc: Uuid) -> Result<()> {
        let Some(social) = &self.social else { return Ok(()) };
        let (entity, sovereign) = self.political_entities(village).await?;
        let call = |req: reqwest::RequestBuilder| async move {
            let res = req.send().await.map_err(|e| NpcError::upstream("social", 0, e.to_string()))?;
            let status = res.status().as_u16();
            if settled(status) { Ok(()) } else { Err(NpcError::upstream("social", status, "politics refused")) }
        };
        call(self.http.put(format!("{social}/api/internal/players/{npc}/politics")).bearer_auth(self.token.bearer().await?).json(&json!({ "entityId": entity }))).await?;
        call(self.http.post(format!("{social}/api/internal/politics/{entity}/appoint-head")).bearer_auth(self.token.bearer().await?).json(&appoint_body(npc, sovereign))).await
    }

    /// Takes the head office from `npc` in its village's entity (it died, or lost the post). `Ok` also when it
    /// was not the head any more (a conflict): a late call never removes a successor.
    pub async fn revoke_head(&self, village: Uuid, npc: Uuid) -> Result<()> {
        let Some(social) = &self.social else { return Ok(()) };
        let (entity, sovereign) = self.political_entities(village).await?;
        let mut body = json!({ "playerId": npc });
        if let Some(s) = sovereign {
            body["revokedBy"] = json!(s);
        }
        let res = self
            .http
            .post(format!("{social}/api/internal/politics/{entity}/revoke-head"))
            .bearer_auth(self.token.bearer().await?)
            .json(&body)
            .send()
            .await
            .map_err(|e| NpcError::upstream("social", 0, e.to_string()))?;
        let status = res.status().as_u16();
        if settled(status) { Ok(()) } else { Err(NpcError::upstream("social", status, "revocation refused")) }
    }

    pub async fn put(&self, notable: Uuid, state: &str, npc: Option<Uuid>) -> Result<()> {
        let res = self
            .http
            .put(format!("{}/api/internal/population/embodiments/{notable}", self.base))
            .bearer_auth(self.token.bearer().await?)
            .json(&json!({ "state": state, "npcId": npc }))
            .send()
            .await
            .map_err(|e| NpcError::upstream("universesimulator", 0, e.to_string()))?;
        if !res.status().is_success() {
            return Err(NpcError::upstream("universesimulator", res.status().as_u16(), format!("embodiment {notable} -> {state} refused")));
        }
        Ok(())
    }
}

/// Body of `appoint-head`: `appointedBy` only when known (social refuses a null).
fn appoint_body(npc: Uuid, sovereign: Option<Uuid>) -> serde_json::Value {
    // `replaceNpc`: the sovereign power names its mayor, a sitting NPC head gives way (a player's never does).
    match sovereign {
        Some(s) => json!({ "playerId": npc, "appointedBy": s, "replaceNpc": true }),
        None => json!({ "playerId": npc, "replaceNpc": true }),
    }
}

/// Whether a call of the appointment went through: a conflict means it was already so.
fn settled(status: u16) -> bool {
    (200..300).contains(&status) || status == 409
}

/// Pure: the embodied mayors still to appoint, as `(notable, village, npc)`; `done`: notables already settled.
pub fn mayors_to_appoint(wanted: &[Wanted], done: &HashSet<Uuid>) -> Vec<(Uuid, Uuid, Uuid)> {
    wanted
        .iter()
        .filter(|w| w.post.as_deref() == Some("mayor") && w.state == "embodied" && !done.contains(&w.notable_id))
        .filter_map(|w| Some((w.notable_id, w.village_id, w.npc_id?)))
        .collect()
}

/// Pure: the mayors we named who are not mayors any more, as `(notable, village, npc)`.
pub fn mayors_to_revoke(wanted: &[Wanted], appointed: &HashMap<Uuid, (Uuid, Uuid)>) -> Vec<(Uuid, Uuid, Uuid)> {
    appointed
        .iter()
        .filter(|(notable, _)| !wanted.iter().any(|w| w.notable_id == **notable && w.post.as_deref() == Some("mayor") && w.state != "released"))
        .map(|(notable, (village, npc))| (*notable, *village, *npc))
        .collect()
}

/// Pause before trying a failed appointment again.
const APPOINT_RETRY: std::time::Duration = std::time::Duration::from_secs(300);

/// Kept across rounds: what was last wanted, so an unreachable simulator does not unplay the NPCs.
pub struct Embodiments {
    api: UsimApi,
    wanted: Vec<Wanted>,
    /// Mayors settled, with their village and NPC: not asked again, and revoked when they stop being the mayor.
    appointed: HashMap<Uuid, (Uuid, Uuid)>,
    /// Notable -> when an appointment that failed may be tried again.
    retry_at: HashMap<Uuid, std::time::Instant>,
}

impl Embodiments {
    pub fn new(cfg: &UsimConfig) -> Self {
        Self { api: UsimApi::new(cfg), wanted: Vec::new(), appointed: HashMap::new(), retry_at: HashMap::new() }
    }

    /// One round, before the roster is taken: declares and releases through `m`, reports to universesimulator.
    /// Returns the definitions of the NPCs that embody a notable, to play them with.
    pub async fn round(&mut self, m: &mut Manager, store: &Store, playing: &HashSet<Uuid>, mind: Option<&str>) -> Vec<Definition> {
        match self.api.list().await {
            Ok(w) => self.wanted = w,
            Err(e) => warn!(error = %e, "universesimulator unreachable: the embodied notables keep playing"),
        }
        let links: HashMap<Uuid, Uuid> = store
            .declared()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(npc, key)| Some((key.strip_prefix(KEY_PREFIX)?.parse().ok()?, npc)))
            .collect();
        let held: HashSet<Uuid> = m.npcs.iter().map(|n| n.id).collect();
        for step in plan(&self.wanted, &links, &held, playing) {
            if let Err(e) = self.apply(&step, m, store).await {
                warn!(?step, error = %e, "embodiment step failed; tried again at the next round");
            }
        }
        self.revoke_old_mayors().await;
        self.appoint_mayors().await;
        // Played from what is linked now (a notable declared this round is played from the next one).
        let links: HashMap<Uuid, Uuid> = store
            .declared()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(npc, key)| Some((key.strip_prefix(KEY_PREFIX)?.parse().ok()?, npc)))
            .collect();
        self.wanted
            .iter()
            .filter(|w| w.state != "released")
            .filter_map(|w| definition_of(w, *links.get(&w.notable_id)?, mind).map_err(|e| warn!(notable = %w.notable_id, error = %e, "no definition for the notable")).ok())
            .collect()
    }

    /// A mayor that is not the mayor any more (the post was given to another, left vacant, or the notable is gone)
    /// loses the head office, in the name of the power that named it.
    async fn revoke_old_mayors(&mut self) {
        for (notable, village, npc) in mayors_to_revoke(&self.wanted, &self.appointed) {
            match self.api.revoke_head(village, npc).await {
                Ok(()) => {
                    info!(%notable, %village, %npc, "mayor no longer in office: head office taken back");
                    self.appointed.remove(&notable);
                }
                Err(e) => warn!(%notable, %village, error = %e, "mayor not revoked; tried again at the next round"),
            }
        }
    }

    /// An embodied mayor becomes the head of its village's political entity, when that office is vacant.
    /// A head already in place (a player's, or this mayor's own) is never replaced.
    async fn appoint_mayors(&mut self) {
        let now = std::time::Instant::now();
        for (notable, village, npc) in mayors_to_appoint(&self.wanted, &self.appointed.keys().copied().collect()) {
            if self.retry_at.get(&notable).is_some_and(|t| *t > now) {
                continue;
            }
            match self.api.appoint_head(village, npc).await {
                Ok(()) => {
                    info!(%notable, %village, %npc, "mayor settled in its village's political entity");
                    self.appointed.insert(notable, (village, npc));
                }
                Err(e) => {
                    warn!(%notable, %village, error = %e, "mayor not appointed; tried again later");
                    self.retry_at.insert(notable, now + APPOINT_RETRY);
                }
            }
        }
    }

    async fn apply(&self, step: &Step, m: &mut Manager, store: &Store) -> Result<()> {
        match step {
            Step::Declare(notable) => {
                let npc = m.declare(Default::default()).await?;
                store.declare(npc.id, &format!("{KEY_PREFIX}{notable}")).await?;
                info!(%notable, npc = %npc.name, id = %npc.id, "NPC declared for a notable");
                m.npcs.push(npc.clone());
                self.api.put(*notable, "requested", None).await.ok();
                self.api.put(*notable, "arriving", Some(npc.id)).await
            }
            Step::ReportArriving { notable, npc } => self.api.put(*notable, "arriving", Some(*npc)).await,
            Step::ReportEmbodied { notable, npc } => self.api.put(*notable, "embodied", Some(*npc)).await,
            Step::Release { notable, npc } => {
                // A released notable that was the head leaves the office vacant (nothing if it was not).
                if let Some(w) = self.wanted.iter().find(|w| w.notable_id == *notable) {
                    if let Err(e) = self.api.revoke_head(w.village_id, *npc).await {
                        warn!(%notable, error = %e, "head office not taken back from a released notable");
                    }
                }
                m.release(*npc).await?;
                m.npcs.retain(|n| n.id != *npc);
                store.drop_npc(*npc).await?;
                info!(%notable, id = %npc, "NPC of a released notable let go");
                Ok(())
            }
            Step::Forget { notable } => {
                let linked = store.declared().await?.into_iter().find(|(_, k)| k == &format!("{KEY_PREFIX}{notable}"));
                if let Some((npc, _)) = linked {
                    store.drop_npc(npc).await?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: u128, state: &str) -> Wanted {
        Wanted { notable_id: Uuid::from_u128(id), village_id: Uuid::from_u128(0xa), post: Some("mayor".into()), traits: json!({ "character": 0.8 }), state: state.into(), npc_id: None }
    }

    fn set(ids: &[u128]) -> HashSet<Uuid> {
        ids.iter().map(|i| Uuid::from_u128(*i)).collect()
    }

    #[test]
    fn a_requested_notable_gets_an_npc_once() {
        let wanted = [w(1, "requested")];
        assert_eq!(plan(&wanted, &HashMap::new(), &set(&[]), &set(&[])), vec![Step::Declare(Uuid::from_u128(1))]);
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert_eq!(plan(&wanted, &links, &set(&[100]), &set(&[])), vec![Step::ReportArriving { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }], "declared: say so, do not declare again");
    }

    #[test]
    fn an_arriving_npc_in_game_is_reported_embodied() {
        let wanted = [w(1, "arriving")];
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert!(plan(&wanted, &links, &set(&[100]), &set(&[])).is_empty(), "not in game yet");
        assert_eq!(plan(&wanted, &links, &set(&[100]), &set(&[100])), vec![Step::ReportEmbodied { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }]);
        assert!(plan(&[w(1, "embodied")], &links, &set(&[100]), &set(&[100])).is_empty(), "nothing to say twice");
    }

    #[test]
    fn a_released_notable_lets_its_npc_go_and_a_lost_npc_is_forgotten() {
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert_eq!(plan(&[w(1, "released")], &links, &set(&[100]), &set(&[])), vec![Step::Release { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }]);
        assert!(plan(&[w(1, "released")], &HashMap::new(), &set(&[]), &set(&[])).is_empty());
        assert_eq!(plan(&[w(1, "embodied")], &links, &set(&[]), &set(&[])), vec![Step::Forget { notable: Uuid::from_u128(1) }], "the NPC left the token");
        assert_eq!(plan(&[w(1, "embodied")], &HashMap::new(), &set(&[]), &set(&[])), vec![Step::Declare(Uuid::from_u128(1))], "the store was lost: another NPC");
    }

    #[test]
    fn the_definition_names_the_npc_and_carries_the_character() {
        let npc = Uuid::from_u128(100);
        let d = definition_of(&w(1, "arriving"), npc, None).unwrap();
        assert_eq!(d.npc.as_deref(), Some(npc.to_string().as_str()));
        assert!((d.traits["sociable"] - 0.8).abs() < 1e-9 && (d.traits["calm"] - 0.2).abs() < 1e-9);
        assert_eq!(d.key(), format!("notable:{}", Uuid::from_u128(1)));
        let with_mind = definition_of(&w(1, "arriving"), npc, Some("villager")).unwrap();
        assert_eq!(with_mind.mind.as_deref(), Some("villager"));
        // A notable with no post or traits still gets a valid definition.
        let bare = Wanted { post: None, traits: json!({}), ..w(2, "arriving") };
        assert!(definition_of(&bare, npc, None).is_ok());
    }

    #[test]
    fn only_an_embodied_mayor_not_yet_settled_is_appointed() {
        let mut mayor = w(1, "embodied");
        mayor.npc_id = Some(Uuid::from_u128(9));
        let mut merchant = w(2, "embodied");
        merchant.post = Some("merchant".into());
        merchant.npc_id = Some(Uuid::from_u128(8));
        let mut arriving = w(3, "arriving");
        arriving.npc_id = Some(Uuid::from_u128(7));
        let wanted = [mayor.clone(), merchant, arriving];
        assert_eq!(mayors_to_appoint(&wanted, &HashSet::new()), vec![(mayor.notable_id, mayor.village_id, Uuid::from_u128(9))]);
        assert!(mayors_to_appoint(&wanted, &set(&[1])).is_empty());
    }

    #[test]
    fn a_mayor_who_lost_the_post_or_is_gone_is_revoked_and_the_current_one_is_not() {
        let (village, npc) = (Uuid::from_u128(0xa), Uuid::from_u128(9));
        let appointed: HashMap<Uuid, (Uuid, Uuid)> = [(Uuid::from_u128(1), (village, npc))].into();
        let mayor = w(1, "embodied");
        assert!(mayors_to_revoke(std::slice::from_ref(&mayor), &appointed).is_empty(), "still the mayor");
        let mut lost = mayor.clone();
        lost.post = None;
        assert_eq!(mayors_to_revoke(&[lost], &appointed).len(), 1, "the post went to another or is vacant");
        let mut released = mayor;
        released.state = "released".into();
        assert_eq!(mayors_to_revoke(&[released], &appointed).len(), 1);
        assert_eq!(mayors_to_revoke(&[], &appointed).len(), 1, "no longer listed");
    }

    #[test]
    fn a_conflict_counts_as_settled() {
        assert!(settled(200) && settled(204) && settled(409));
        assert!(!settled(403) && !settled(404) && !settled(500));
    }

    #[test]
    fn the_appointing_power_is_sent_only_when_known() {
        let (npc, ares) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(appoint_body(npc, None), json!({ "playerId": npc, "replaceNpc": true }));
        assert_eq!(appoint_body(npc, Some(ares)), json!({ "playerId": npc, "appointedBy": ares, "replaceNpc": true }));
    }
}
