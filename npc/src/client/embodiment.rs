//! The notables of universesimulator the game should have a body for (the holders of a post: mayor, merchant),
//! embodied by NPCs of this client (population plan, lot 7). The mayors are kept in office in social by
//! `politics`. The client reads what is wanted, declares an NPC
//! for each notable that has none, plays it on a definition built from the notable's traits, and says how far
//! it is. The gateway holds no data: this client is the one that talks to universesimulator.
//!
//! The NPC keeps the name it was declared with, and the notable takes its face (universesimulator sets the
//! notable's `appearance_uuid` to the NPC's id when it is embodied). A notable that is no longer wanted (died)
//! has its NPC released.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    brain::Shared,
    companies::Holders,
    definition::Definition,
    journal::{self, VillageTime},
    manage::Manager,
    politics::{plain, Entities, MayorOffice, Office, SocialPolitics, MAYOR},
    service_http::ServiceHttp,
    settlers::{Office as VillageOffice, Told},
    store::Store,
};
use crate::{
    error::{NpcError, Result},
    keycloak::service_token::ServiceToken,
};

/// What an NPC is kept under in the store while it embodies a notable: `notable:<uuid>`.
pub const KEY_PREFIX: &str = "notable:";

fn key_of(notable: Uuid) -> String {
    format!("{KEY_PREFIX}{notable}")
}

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
pub fn plan(
    wanted: &[Wanted],
    links: &HashMap<Uuid, Uuid>,
    held: &HashSet<Uuid>,
    playing: &HashSet<Uuid>,
) -> Vec<Step> {
    let mut steps = Vec::new();
    for w in wanted {
        let link = links.get(&w.notable_id).copied();
        match (w.state.as_str(), link) {
            ("released", Some(npc)) => steps.push(Step::Release { notable: w.notable_id, npc }),
            ("released", None) => {}
            (_, Some(npc)) if !held.contains(&npc) => steps.push(Step::Forget { notable: w.notable_id }),
            ("requested", None) => steps.push(Step::Declare(w.notable_id)),
            ("requested", Some(npc)) => steps.push(Step::ReportArriving { notable: w.notable_id, npc }),
            ("arriving", Some(npc)) if playing.contains(&npc) => {
                steps.push(Step::ReportEmbodied { notable: w.notable_id, npc })
            }
            // Arriving without a link (the store was lost): the NPC cannot be found again, ask for another.
            ("arriving" | "embodied", None) => steps.push(Step::Declare(w.notable_id)),
            _ => {}
        }
    }
    steps
}

/// Who the notable is for the model, by the post they hold. Nothing the game does not have: a mayor grants nothing,
/// a merchant sells at the village's market, not from hand to hand.
fn persona_of(post: Option<&str>) -> &'static str {
    match post {
        Some("mayor") => {
            "Maire du village. Tu tiens à tes habitants et tu parles posément. Tu écoutes les demandes, mais tu ne \
             donnes ni argent, ni passe-droit, ni promesse que tu ne puisses tenir. Tu réponds en une ou deux phrases."
        }
        Some("merchant") => {
            "Marchand du village. Tu connais les prix et tu aimes discuter affaires. Tu ne vends rien de la main à la \
             main : tout passe par le marché. Tu ne donnes pas d'argent. Tu réponds en une ou deux phrases."
        }
        _ => "Personne connue du village. Tu es poli et tu ne promets rien. Tu réponds en une ou deux phrases.",
    }
}

/// The same, for the head of a village whose power has its own word for it.
fn persona_in(post: Option<&str>, office: &Office) -> String {
    if post != Some(MAYOR) || office.title.is_empty() {
        return persona_of(post).to_string();
    }
    let above = match office.power.as_str() {
        "" => String::new(),
        power => format!(" Tu rends des comptes à {power}."),
    };
    persona_of(post).replacen(
        "Maire du village.",
        &format!("{} du village : c'est toi qui le diriges.{above}", office.title),
        1,
    )
}

/// The definition an embodying NPC is played with: a villager's mind, the notable's character as its traits.
/// `office`: what the head of its village is called. `mind`: the mind to use when the client has one (`config/minds/villager.yaml`).
pub fn definition_of(w: &Wanted, npc: Uuid, mind: Option<&str>, office: &Office) -> Result<Definition> {
    let character = w.traits.get("character").and_then(|c| c.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0);
    let name = w.post.clone().unwrap_or_else(|| "notable".into());
    let mut yaml = format!(
        "format_version: 1\nnpc: \"{npc}\"\nname: \"{name}\"\naction_profile: [llm_turn, detect_player_and_greet, take_a_walk]\n\
         llm: {{ tools: [say, no_op], persona: \"{}\" }}\n\
         traits: {{ sociable: {character:.2}, calm: {:.2} }}\ntake_a_walk: {{ radius_m: 15, pause_s: 20, max_distance_m: 40 }}\n",
        persona_in(w.post.as_deref(), office),
        1.0 - character
    );
    if let Some(m) = mind {
        yaml.push_str(&format!("mind: {m}\n"));
    }
    let mut d = Definition::parse_as(&yaml, &key_of(w.notable_id))?;
    // The narration's portraits name an office as the game does (« Directeur de site »), else by its kind (« mayor »).
    let title = if w.post.as_deref() == Some(MAYOR) { office.title.clone() } else { String::new() };
    let title = if title.is_empty() { w.post.clone().unwrap_or_default() } else { title };
    let heads = (w.post.as_deref() == Some(MAYOR)).then(|| w.village_id.to_string());
    d.post = Some(super::portrait::Post { title, at: office.village.clone(), heads });
    Ok(d)
}

/// universesimulator's routes for the notables, called with the client's service account.
pub struct UsimApi(ServiceHttp);

impl UsimApi {
    pub fn new(http: ServiceHttp) -> Self {
        Self(http)
    }

    pub async fn list(&self) -> Result<Vec<Wanted>> {
        Ok(self.0.get_json::<Items>("/api/internal/population/embodiments").await?.items)
    }

    pub async fn put(&self, notable: Uuid, state: &str, npc: Option<Uuid>) -> Result<()> {
        let body = json!({ "state": state, "npcId": npc });
        self.0
            .send(Method::PUT, &format!("/api/internal/population/embodiments/{notable}"), Some(&body), &[])
            .await
            .map(|_| ())
    }

    /// Whom the transfers spare, in all the villages.
    pub async fn keep(&self, kept: &HashMap<Uuid, Vec<i64>>) -> Result<()> {
        let villages: Vec<Value> = kept.iter().map(|(v, who)| json!({ "villageId": v, "citizens": who })).collect();
        self.0
            .send(Method::PUT, "/api/internal/population/kept", Some(&json!({ "villages": villages })), &[])
            .await
            .map(|_| ())
    }

    /// The facts of a village, as the game reads them for its crowd.
    pub async fn facts(&self, village: &str) -> Result<Value> {
        self.0.get_json(&format!("/api/internal/villages/{village}/population")).await
    }

    pub async fn name_of(&self, village: &str) -> Result<String> {
        let v: Value = self.0.get_json(&format!("/api/internal/villages/{village}")).await?;
        Ok(plain(v.pointer("/village/name").and_then(Value::as_str).unwrap_or_default()))
    }

    /// The political entity of a village (its commune in social) and its federation's (ARES, which names
    /// its mayors). Without the federation's, the mayor is still named, only the journal does not say by whom.
    pub async fn political_entities(&self, village: Uuid) -> Result<Entities> {
        let id = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_str).and_then(|e| e.parse::<Uuid>().ok());
        let v: Value = self.0.get_json(&format!("/api/internal/villages/{village}")).await?;
        let commune = id(&v, "/village/politicalEntityId").ok_or_else(|| {
            NpcError::upstream("universesimulator", 0, format!("village {village} has no political entity"))
        })?;
        let sovereign = match id(&v, "/village/federationId") {
            Some(f) => self.0.get_json::<Value>("/api/internal/federations").await.ok().and_then(|l| {
                l.get("items")?
                    .as_array()?
                    .iter()
                    .find(|x| id(x, "/id") == Some(f))
                    .and_then(|x| id(x, "/politicalEntityId"))
            }),
            None => None,
        };
        let village = plain(v.pointer("/village/name").and_then(Value::as_str).unwrap_or_default());
        Ok(Entities { commune, sovereign, village })
    }
}

/// The NPCs this client keeps for notables: notable -> NPC.
async fn links(store: &Store) -> HashMap<Uuid, Uuid> {
    store
        .declared()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(npc, key)| Some((key.strip_prefix(KEY_PREFIX)?.parse().ok()?, npc)))
        .collect()
}

/// Kept across rounds: what was last wanted, so an unreachable simulator does not unplay the NPCs.
pub struct Embodiments {
    api: UsimApi,
    wanted: Vec<Wanted>,
    /// The mayors kept in office in social; `None` without social.
    mayors: Option<MayorOffice>,
    /// The heads of the power's companies, likewise.
    heads: Option<Holders<Uuid>>,
    /// The villages' offices held by citizens, likewise.
    officers: Option<Holders<VillageOffice>>,
    /// Whom the transfers spare, as last told to universesimulator.
    kept: Option<HashMap<Uuid, Vec<i64>>>,
    events_read: Option<Instant>,
}

/// How often the villages' events are read.
const EVENTS_EVERY: Duration = Duration::from_secs(300);

impl Embodiments {
    /// What goes on in the villages its NPCs live in, for their journal. `times`: what time it is there.
    pub async fn follow_events(&mut self, shared: &Shared, times: &HashMap<String, VillageTime>) {
        if self.events_read.is_some_and(|t| t.elapsed() < EVENTS_EVERY) {
            return;
        }
        self.events_read = Some(Instant::now());
        for village in times.keys() {
            let now = crate::clock::unix_s() as i64;
            match self.api.facts(village).await {
                Ok(facts) => {
                    for e in journal::of_facts(village, &facts, now, times.get(village).copied()) {
                        shared.happened(e, now).await;
                    }
                }
                Err(e) => warn!(error = %e, %village, "what goes on there is not known"),
            }
        }
        for village in shared.board.journal.unnamed(times.keys()) {
            if let Ok(name) = self.api.name_of(&village).await {
                shared.board.journal.names.write().unwrap().insert(village, name);
            }
        }
    }

    pub fn new(cfg: &UsimConfig) -> Self {
        let http = reqwest::Client::new();
        let token = Arc::new(ServiceToken::new(
            http.clone(),
            cfg.token_url.clone(),
            cfg.client_id.clone(),
            cfg.client_secret.clone(),
        ));
        let social = cfg
            .social_url
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| ServiceHttp::new(http.clone(), Arc::clone(&token), "social", u));
        Self {
            api: UsimApi::new(ServiceHttp::new(http, token, "universesimulator", &cfg.url)),
            wanted: Vec::new(),
            mayors: social.clone().map(|s| MayorOffice::new(SocialPolitics::new(s))),
            heads: social.clone().map(Holders::new),
            officers: social.map(Holders::new),
            kept: None,
            events_read: None,
        }
    }

    /// Tells the services what the citizens who settled change: who heads a company, whom the transfers spare.
    pub async fn tell(&mut self, told: Told) {
        if let Some(heads) = self.heads.as_mut() {
            heads.reconcile(&told.heads, told.heads_gone).await;
        }
        if let Some(officers) = self.officers.as_mut() {
            officers.reconcile(&told.officers, told.officers_gone).await;
        }
        if self.kept.as_ref() != Some(&told.kept) {
            match self.api.keep(&told.kept).await {
                Ok(()) => self.kept = Some(told.kept),
                Err(e) => warn!(error = %e, "whom the transfers spare is not told; tried again at the next round"),
            }
        }
    }

    /// One round, before the roster is taken: declares and releases through `m`, reports to universesimulator.
    /// Returns the definitions of the NPCs that embody a notable, to play them with.
    pub async fn round(
        &mut self,
        m: &mut Manager,
        store: &Store,
        playing: &HashSet<Uuid>,
        mind: Option<&str>,
    ) -> Vec<Definition> {
        match self.api.list().await {
            Ok(w) => self.wanted = w,
            Err(e) => warn!(error = %e, "universesimulator unreachable: the embodied notables keep playing"),
        }
        let held: HashSet<Uuid> = m.npcs.iter().map(|n| n.id).collect();
        for step in plan(&self.wanted, &links(store).await, &held, playing) {
            if let Err(e) = self.apply(&step, m, store).await {
                warn!(?step, error = %e, "embodiment step failed; tried again at the next round");
            }
        }
        if let Some(mayors) = self.mayors.as_mut() {
            mayors.reconcile(&self.api, &self.wanted).await;
        }
        let offices = match self.mayors.as_mut() {
            Some(mayors) => mayors.offices(&self.api, &self.wanted).await,
            None => HashMap::new(),
        };
        let usual = Office::default();
        // Played from what is linked now (a notable declared this round is played from the next one).
        let links = links(store).await;
        self.wanted
            .iter()
            .filter(|w| w.state != "released")
            .filter_map(|w| {
                definition_of(w, *links.get(&w.notable_id)?, mind, offices.get(&w.village_id).unwrap_or(&usual))
                    .map_err(|e| warn!(notable = %w.notable_id, error = %e, "no definition for the notable"))
                    .ok()
            })
            .collect()
    }

    async fn apply(&mut self, step: &Step, m: &mut Manager, store: &Store) -> Result<()> {
        match step {
            Step::Declare(notable) => {
                let npc = m.declare(Default::default()).await?;
                store.declare(npc.id, &key_of(*notable)).await?;
                info!(%notable, npc = %npc.name, id = %npc.id, "NPC declared for a notable");
                m.npcs.push(npc.clone());
                self.api.put(*notable, "requested", None).await.ok();
                self.api.put(*notable, "arriving", Some(npc.id)).await
            }
            Step::ReportArriving { notable, npc } => self.api.put(*notable, "arriving", Some(*npc)).await,
            Step::ReportEmbodied { notable, npc } => self.api.put(*notable, "embodied", Some(*npc)).await,
            Step::Release { notable, npc } => {
                let village = self.wanted.iter().find(|w| w.notable_id == *notable).map(|w| w.village_id);
                if let (Some(mayors), Some(village)) = (self.mayors.as_mut(), village) {
                    mayors.released(&self.api, *notable, village, *npc).await;
                }
                m.release(*npc).await?;
                m.npcs.retain(|n| n.id != *npc);
                store.drop_npc(*npc).await?;
                info!(%notable, id = %npc, "NPC of a released notable let go");
                Ok(())
            }
            Step::Forget { notable } => {
                let linked = store.declared().await?.into_iter().find(|(_, k)| *k == key_of(*notable));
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
        Wanted {
            notable_id: Uuid::from_u128(id),
            village_id: Uuid::from_u128(0xa),
            post: Some("mayor".into()),
            traits: json!({ "character": 0.8 }),
            state: state.into(),
            npc_id: None,
        }
    }

    fn set(ids: &[u128]) -> HashSet<Uuid> {
        ids.iter().map(|i| Uuid::from_u128(*i)).collect()
    }

    #[test]
    fn a_requested_notable_gets_an_npc_once() {
        let wanted = [w(1, "requested")];
        assert_eq!(plan(&wanted, &HashMap::new(), &set(&[]), &set(&[])), vec![Step::Declare(Uuid::from_u128(1))]);
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert_eq!(
            plan(&wanted, &links, &set(&[100]), &set(&[])),
            vec![Step::ReportArriving { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }],
            "declared: say so, do not declare again"
        );
    }

    #[test]
    fn an_arriving_npc_in_game_is_reported_embodied() {
        let wanted = [w(1, "arriving")];
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert!(plan(&wanted, &links, &set(&[100]), &set(&[])).is_empty(), "not in game yet");
        assert_eq!(
            plan(&wanted, &links, &set(&[100]), &set(&[100])),
            vec![Step::ReportEmbodied { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }]
        );
        assert!(plan(&[w(1, "embodied")], &links, &set(&[100]), &set(&[100])).is_empty(), "nothing to say twice");
    }

    #[test]
    fn a_released_notable_lets_its_npc_go_and_a_lost_npc_is_forgotten() {
        let links = HashMap::from([(Uuid::from_u128(1), Uuid::from_u128(100))]);
        assert_eq!(
            plan(&[w(1, "released")], &links, &set(&[100]), &set(&[])),
            vec![Step::Release { notable: Uuid::from_u128(1), npc: Uuid::from_u128(100) }]
        );
        assert!(plan(&[w(1, "released")], &HashMap::new(), &set(&[]), &set(&[])).is_empty());
        assert_eq!(
            plan(&[w(1, "embodied")], &links, &set(&[]), &set(&[])),
            vec![Step::Forget { notable: Uuid::from_u128(1) }],
            "the NPC left the token"
        );
        assert_eq!(
            plan(&[w(1, "embodied")], &HashMap::new(), &set(&[]), &set(&[])),
            vec![Step::Declare(Uuid::from_u128(1))],
            "the store was lost: another NPC"
        );
    }

    #[test]
    fn the_definition_names_the_npc_and_carries_the_character() {
        let npc = Uuid::from_u128(100);
        let d = definition_of(&w(1, "arriving"), npc, None, &Office::default()).unwrap();
        assert_eq!(d.npc.as_deref(), Some(npc.to_string().as_str()));
        assert!((d.traits["sociable"] - 0.8).abs() < 1e-9 && (d.traits["calm"] - 0.2).abs() < 1e-9);
        assert_eq!(d.key(), format!("notable:{}", Uuid::from_u128(1)));
        assert!(d.action_profile.iter().any(|a| a == "llm_turn"), "a notable talks with the players");
        assert!(format!("{:?}", d.llm).contains("Maire du village"));
        let with_mind = definition_of(&w(1, "arriving"), npc, Some("villager"), &Office::default()).unwrap();
        assert_eq!(with_mind.mind.as_deref(), Some("villager"));
        let ares = Office { title: "Directeur de site".into(), power: "ARES".into(), village: "M0001".into() };
        let director = format!("{:?}", definition_of(&w(1, "arriving"), npc, None, &ares).unwrap().llm);
        assert!(director.contains("Directeur de site du village") && director.contains("comptes à ARES"), "{director}");
        assert!(!director.contains("Maire"));
        let post = definition_of(&w(1, "arriving"), npc, None, &ares).unwrap().post.unwrap();
        assert_eq!((post.title.as_str(), post.at.as_str()), ("Directeur de site", "M0001"));
        assert_eq!(post.heads, Some(w(1, "arriving").village_id.to_string()));
        // A notable with no post or traits still gets a valid definition.
        let bare = Wanted { post: None, traits: json!({}), ..w(2, "arriving") };
        assert!(definition_of(&bare, npc, None, &Office::default()).is_ok());
    }
}
