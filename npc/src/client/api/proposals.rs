//! Who may do what in the studio, and the texts that wait for a lead (`docs/STUDIO_NARRATION.md`): a **narrator** writes
//! and tries, a **narration lead** publishes. What a narrator saves is a proposal, theirs until it is published,
//! and nothing of it is played; a published one is a version like any other, under its author's name.
//!
//! Roles are Keycloak's (`narrator`, `narration_lead`; `admin` and `supervisor` may do all). An owner (a player's
//! own client, the machines' token) may do all, too.

use super::*;
use crate::{auth::Caller, client::store::Proposal, dialogue::Dialogue};

const NARRATOR: &str = "narrator";
const LEAD: &str = "narration_lead";

/// Who the request in hand comes from.
#[derive(Debug, Clone)]
pub(super) struct Who {
    pub name: Option<String>,
    /// Sees the backstage (stories, secrets).
    pub narrates: bool,
    /// What they save is in use at once.
    pub publishes: bool,
    /// Reads what NPCs live and heard (moderation).
    pub oversees: bool,
    /// All the rest: settings, NPCs in game.
    pub manages: bool,
}

tokio::task_local! {
    static WHO: Who;
}

impl Who {
    /// The owner of the client, or a machine. One acting for somebody (the admin panel's BFF, which names them) does not
    /// know whether they are of the narration: no backstage.
    pub fn owner(headers: &axum::http::HeaderMap) -> Self {
        let name = crate::client::operator::actor(headers);
        Self { narrates: name.is_none(), name, publishes: true, oversees: true, manages: true }
    }

    fn staff(c: &Caller) -> Self {
        let manages = c.require_admin().is_ok();
        let publishes = manages || c.roles.contains(LEAD);
        let narrates = publishes || c.roles.contains(NARRATOR);
        Self { name: Some(c.label()), narrates, publishes, oversees: c.is_staff(), manages }
    }

    /// Outside a request (a test, a task): the owner.
    pub fn now() -> Self {
        WHO.try_with(Clone::clone).unwrap_or(Self {
            name: None,
            narrates: true,
            publishes: true,
            oversees: true,
            manages: true,
        })
    }

    /// Whose proposals they are.
    fn author(&self) -> String {
        self.name.clone().unwrap_or_default()
    }
}

/// Refused to who does not publish.
pub(super) fn may_publish() -> Result<()> {
    match Who::now().publishes {
        true => Ok(()),
        false => Err(NpcError::Forbidden("narration lead role required".into())),
    }
}

/// What a signed-in member may ask. Moderators read and try; the narration also writes behaviours, and does not
/// read what players told an NPC, which is the moderation's.
pub(super) fn door(c: &Caller, method: &axum::http::Method, path: &str) -> Option<Who> {
    let who = Who::staff(c);
    let reads = matches!(*method, axum::http::Method::GET | axum::http::Method::HEAD);
    let tries = matches!(
        path,
        "/api/characters/talk"
            | "/api/characters/prompt"
            | "/api/dialogues/try"
            | "/api/dialogues/translations"
            | "/api/minds/try"
            | "/api/lore/search"
    );
    // The story's writes are a lead's: the handlers see to it.
    let behaviours = ["/api/content/", "/api/proposals", "/api/story"].iter().any(|p| path.starts_with(p));
    // The live list is the list of the NPCs, every second.
    let live = path == "/api/live/ticket";
    let helps = matches!(path, "/api/characters/persona" | "/api/characters/bench" | "/api/dialogues/translate");
    let reads_for_all = behaviours
        || matches!(
            path,
            "/api/status"
                | "/api/npcs"
                | "/api/dashboard"
                | "/api/definitions"
                | "/api/definitions/catalog"
                | "/api/minds/catalog"
                | "/api/lore"
        )
        || path.starts_with("/api/names/");
    let staff = c.is_staff();
    let ok = who.manages
        || (staff && (reads || tries || path == "/mcp"))
        || (live && (staff || who.narrates))
        || (who.narrates && (tries || behaviours || helps || (reads && reads_for_all)))
        || (who.publishes && path.starts_with("/api/characters/") && path.ends_with("/rename"));
    ok.then_some(who)
}

/// Keeps who it is for the whole request (set by the client's door, `api::auth`).
pub(super) async fn signed(req: Request, next: Next) -> Response {
    let who = req.extensions().get::<Who>().cloned().unwrap_or_else(|| Who::owner(req.headers()));
    WHO.scope(who, next.run(req)).await
}

// ─── The backstage ───────────────────────────────────────────────────────────

/// Where a behaviour keeps it.
fn backstage(kind: Kind, form: &mut serde_yaml::Value) -> Option<&mut serde_yaml::Mapping> {
    match kind {
        Kind::Definition | Kind::Portrait => form.as_mapping_mut(),
        Kind::Template => form.get_mut("definition")?.as_mapping_mut(),
        Kind::Dialogue | Kind::Mind => None,
    }
}

/// What is for the narration alone, taken out of `form`: the backstage, the story to come, the secrets behind the
/// dodges (by the words that bring them up). Empty: it had none.
fn hidden(kind: Kind, form: &mut serde_yaml::Value) -> Vec<(serde_yaml::Value, serde_yaml::Value)> {
    let Some(m) = backstage(kind, form) else { return Vec::new() };
    let mut out: Vec<_> = ["backstage", "arc"].iter().filter_map(|k| Some(((*k).into(), m.remove(*k)?))).collect();
    for d in m.get_mut("dodges").and_then(|d| d.as_sequence_mut()).into_iter().flatten() {
        let about = d.get("about").cloned().unwrap_or_default();
        out.extend(d.as_mapping_mut().and_then(|d| d.remove("reveal")).map(|r| (about, r)));
    }
    out
}

/// The text as this reader may see it: without the backstage nor the secrets for who is not of the narration.
pub(super) fn seen(kind: Kind, yaml: String) -> String {
    if Who::now().narrates {
        return yaml;
    }
    let Ok(mut form) = serde_yaml::from_str::<serde_yaml::Value>(&yaml) else { return String::new() };
    match hidden(kind, &mut form).is_empty() {
        true => yaml,
        false => serde_yaml::to_string(&form).unwrap_or_default(),
    }
}

/// Saved by someone who does not see it, what is for the narration stays as it was.
pub(super) async fn with_backstage(api: &Api, kind: Kind, name: &str, yaml: &str) -> Result<String> {
    if Who::now().narrates {
        return Ok(yaml.to_string());
    }
    let Some(old) = api.shared.store.version(kind.key(), name, None).await?.and_then(|v| v.yaml) else {
        return Ok(yaml.to_string());
    };
    let kept = hidden(kind, &mut serde_yaml::from_str(&old)?);
    if kept.is_empty() {
        return Ok(yaml.to_string());
    }
    let mut new: serde_yaml::Value = serde_yaml::from_str(yaml)?;
    if let Some(m) = backstage(kind, &mut new) {
        for (whose, v) in kept {
            if whose.is_string() {
                m.insert(whose, v);
                continue;
            }
            // A secret goes back behind the subject it was behind; with the subject, it goes.
            let dodges = m.get_mut("dodges").and_then(|d| d.as_sequence_mut()).into_iter().flatten();
            if let Some(d) = dodges.filter(|d| d.get("about") == Some(&whose)).find_map(|d| d.as_mapping_mut()) {
                d.insert("reveal".into(), v);
            }
        }
    }
    Ok(serde_yaml::to_string(&new)?)
}

// ─── Proposals ───────────────────────────────────────────────────────────────

/// Kept for a lead to publish. Returns the version it was written from.
pub(super) async fn propose(
    api: &Api,
    kind: Kind,
    name: &str,
    yaml: &str,
    note: Option<&str>,
    base: Option<i64>,
) -> Result<i64> {
    let author = Who::now().author();
    let store = &api.shared.store;
    let base = match base {
        Some(b) => b,
        None => store.version(kind.key(), name, None).await?.filter(|v| v.yaml.is_some()).map_or(0, |v| v.version),
    };
    store.propose(kind.key(), name, &author, base, yaml, note).await?;
    info!(kind = kind.key(), %name, by = %author, "proposal kept");
    Ok(base)
}

/// This narrator's own proposal, which they go on writing. None for who publishes.
pub(super) async fn own(api: &Api, kind: Kind, name: &str) -> Result<Option<Proposal>> {
    let who = Who::now();
    if who.publishes {
        return Ok(None);
    }
    Ok(api
        .shared
        .store
        .proposals(Some(&who.author()))
        .await?
        .into_iter()
        .find(|p| p.kind == kind.key() && p.name == name))
}

/// The names of what this narrator proposes, by kind.
pub(super) async fn own_of(api: &Api, kind: Kind) -> Result<Vec<Proposal>> {
    let who = Who::now();
    if who.publishes {
        return Ok(Vec::new());
    }
    let all = api.shared.store.proposals(Some(&who.author())).await?;
    Ok(all.into_iter().filter(|p| p.kind == kind.key()).collect())
}

/// What a trial plays as if it were in use: a narrator's own proposals, or for a lead those of `author`, whose
/// character they try before publishing it.
#[derive(Default)]
pub(super) struct Tried {
    pub dialogues: HashMap<String, Arc<Dialogue>>,
    pub minds: HashMap<String, Arc<crate::mind::model::Mind>>,
}

pub(super) async fn tried(api: &Api, author: Option<&str>) -> Result<Tried> {
    let who = Who::now();
    let author = match author {
        Some(a) if who.publishes || a == who.author() => a.to_string(),
        Some(_) => return Err(NpcError::Forbidden("these proposals are somebody else's".into())),
        None if who.publishes => return Ok(Tried::default()),
        None => who.author(),
    };
    let mut out = Tried::default();
    for p in api.shared.store.proposals(Some(&author)).await? {
        match Kind::parse(&p.kind)? {
            Kind::Dialogue => {
                if let Ok(d) = Dialogue::parse(&p.yaml) {
                    out.dialogues.insert(p.name, Arc::new(d));
                }
            }
            Kind::Mind => {
                if let Ok(m) = crate::mind::model::Mind::parse(&p.yaml) {
                    out.minds.insert(p.name, Arc::new(m));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Those to publish (all of them), or one's own.
pub(super) async fn list(State(api): State<Api>) -> Result<Json<Value>> {
    let who = Who::now();
    if !who.narrates && !who.publishes {
        return Err(NpcError::Forbidden("narrator role required".into()));
    }
    let author = who.author();
    let all = api.shared.store.proposals((!who.publishes).then_some(author.as_str())).await?;
    let mut items = Vec::new();
    for p in all {
        let kind = Kind::parse(&p.kind)?;
        let used = api.shared.store.version(kind.key(), &p.name, None).await?.filter(|v| v.yaml.is_some());
        let yaml = seen(kind, p.yaml);
        items.push(json!({
            "form": serde_yaml::from_str::<Value>(&yaml).ok(),
            "kind": kind.key(),
            "name": p.name,
            "author": p.author,
            "note": p.note,
            "at": p.at.format(&time::format_description::well_known::Rfc3339).ok(),
            "comment": p.comment,
            "yaml": yaml,
            "inUse": used.as_ref().and_then(|v| v.yaml.clone()).map(|y| seen(kind, y)),
            // Someone published another version since: to look at before publishing this one over it.
            "outdated": used.map_or(0, |v| v.version) != p.base,
        }));
    }
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Which {
    kind: String,
    name: String,
    author: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PublishBody {
    items: Vec<Which>,
    /// Over a version that came in since they were written, too.
    #[serde(default)]
    over: bool,
}

async fn find(api: &Api, w: &Which) -> Result<(Kind, Proposal)> {
    let kind = Kind::parse(&w.kind)?;
    let all = api.shared.store.proposals(Some(&w.author)).await?;
    all.into_iter()
        .find(|p| p.kind == kind.key() && p.name == w.name)
        .map(|p| (kind, p))
        .ok_or_else(|| NpcError::NotFound(format!("proposal {} '{}' of {}", kind.key(), w.name, w.author)))
}

/// A character goes with its mind and its dialogues: what the others name comes first. One that cannot be published
/// stays, with why; the others are.
pub(super) async fn publish(State(api): State<Api>, Json(b): Json<PublishBody>) -> Result<Json<Value>> {
    may_publish()?;
    let mut all = Vec::new();
    for w in &b.items {
        all.push(find(&api, w).await?);
    }
    all.sort_by_key(|(k, _)| match k {
        Kind::Dialogue => 0,
        Kind::Mind => 1,
        Kind::Template | Kind::Portrait => 2,
        Kind::Definition => 3,
    });
    let (mut published, mut refused) = (Vec::new(), Vec::new());
    for (kind, p) in all {
        let by = crate::client::store::By { author: Some(p.author.clone()), base: (!b.over).then_some(p.base) };
        match save_by(&api, kind, &p.name, &p.yaml, p.note.as_deref(), by).await {
            Ok(version) => {
                api.shared.store.drop_proposal(kind.key(), &p.name, &p.author, p.at).await?;
                published.push(json!({ "kind": kind.key(), "name": p.name, "version": version }));
            }
            Err(e) => refused.push(json!({ "kind": kind.key(), "name": p.name, "why": e.to_string() })),
        }
    }
    info!(by = ?Who::now().name, published = published.len(), refused = refused.len(), "proposals published");
    Ok(Json(json!({ "published": published, "refused": refused })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReturnBody {
    kind: String,
    name: String,
    author: String,
    /// What to change, for its author.
    comment: String,
}

/// Back to its author, with what to change.
pub(super) async fn send_back(State(api): State<Api>, Json(b): Json<ReturnBody>) -> Result<StatusCode> {
    may_publish()?;
    let (kind, p) = find(&api, &Which { kind: b.kind, name: b.name, author: b.author }).await?;
    let comment: String = b.comment.trim().chars().take(1000).collect();
    if comment.is_empty() {
        return Err(NpcError::BadRequest("say what to change".into()));
    }
    api.shared.store.comment_proposal(kind.key(), &p.name, &p.author, &comment).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Its author gives it up, or a lead drops it.
pub(super) async fn withdraw(State(api): State<Api>, Json(w): Json<Which>) -> Result<StatusCode> {
    let who = Who::now();
    if !who.publishes && who.author() != w.author {
        return Err(NpcError::Forbidden("this proposal is somebody else's".into()));
    }
    let (kind, p) = find(&api, &w).await?;
    api.shared.store.drop_proposal(kind.key(), &p.name, &p.author, p.at).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a narrator's proposal names may be proposed too.
pub(super) async fn proposed_names(api: &Api, kind: Kind) -> Result<std::collections::HashSet<String>> {
    Ok(own_of(api, kind).await?.into_iter().map(|p| p.name).collect())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::client::store::Store;

    fn caller(name: &str, roles: &[&str]) -> Caller {
        Caller { id: Uuid::nil(), username: Some(name.into()), roles: roles.iter().map(|r| r.to_string()).collect() }
    }

    pub(crate) async fn api() -> Api {
        let shared = Arc::new(Shared {
            store: Arc::new(Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared,
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        }
    }

    #[test]
    fn each_role_has_its_door() {
        let (get, post, put) = (axum::http::Method::GET, axum::http::Method::POST, axum::http::Method::PUT);
        let opens = |roles: &[&str], m: &axum::http::Method, path: &str| door(&caller("x", roles), m, path).is_some();
        // The narration writes and tries; it has neither the settings nor what players told an NPC.
        for role in [NARRATOR, LEAD] {
            assert!(
                opens(&[role], &put, "/api/content/definitions/lea") && opens(&[role], &post, "/api/characters/talk")
            );
            assert!(opens(&[role], &get, "/api/npcs") && opens(&[role], &get, "/api/proposals"));
            for (m, path) in [
                (&put, "/api/settings/llm"),
                (&get, "/api/npcs/1/memories"),
                (&get, "/api/npcs/1/unheard"),
                (&get, "/api/backup"),
                (&post, "/api/npcs/1/pause"),
                (&post, "/mcp"),
            ] {
                assert!(!opens(&[role], m, path), "{role} {path}");
            }
        }
        assert!(
            opens(&[LEAD], &post, "/api/characters/lea/rename")
                && !opens(&[NARRATOR], &post, "/api/characters/lea/rename")
        );
        // Moderators read and try, admins do all, players nothing.
        assert!(
            opens(&["moderator"], &get, "/api/npcs/1/memories") && opens(&["moderator"], &post, "/api/characters/talk")
        );
        assert!(!opens(&["moderator"], &put, "/api/content/definitions/lea"));
        assert!(opens(&["admin"], &put, "/api/settings/llm") && !opens(&["player"], &get, "/api/status"));
        let who = door(&caller("m", &["moderator"]), &get, "/api/status").unwrap();
        assert!(!who.narrates && !who.publishes);
    }

    #[tokio::test]
    async fn a_narrator_proposes_a_lead_publishes_and_a_moderator_never_sees_the_secret() {
        let api = api().await;
        let as_ = |roles: &[&str]| Who::staff(&caller(roles[0], roles));
        let content = |kind: &str, name: &str| (State(api.clone()), Path((kind.to_string(), name.to_string())));
        let body = |v: Value| Json(serde_json::from_value::<SaveBody>(v).unwrap());
        let read = |kind: &'static str, name: &'static str| {
            let (s, p) = content(kind, name);
            async move { content_get(s, p, Query(VersionQuery::default())).await }
        };
        let lea = json!({ "format_version": 1, "name": "Léa Morel", "action_profile": ["llm_turn"],
            "dialogues": ["forgeron_minerai"], "llm": { "persona": "Docker", "tools": ["say"] },
            "backstage": { "secrets": "Elle a saboté le puits." } });
        // A character with a dialogue of its own: both wait, neither is in use.
        WHO.scope(as_(&[NARRATOR]), async {
            let (s, p) = content("definitions", "lea");
            let orphan = content_save(s, p, body(json!({ "form": lea }))).await;
            assert!(orphan.is_err(), "what it names is nowhere yet");
            let (s, p) = content("dialogues", "forgeron_minerai");
            let _ = content_save(s, p, body(json!({ "yaml": crate::dialogue::tests::FORGE }))).await.unwrap();
            let (s, p) = content("definitions", "lea");
            let Json(r) = content_save(s, p, body(json!({ "form": lea, "base": 0 }))).await.unwrap();
            assert_eq!(r["proposed"], true);
            assert_eq!(read("definitions", "lea").await.unwrap()["form"]["name"], "Léa Morel", "theirs to go on with");
            let (s, p) = content("definitions", "lea");
            assert!(content_delete(s, p).await.is_err());
            assert!(publish(State(api.clone()), Json(PublishBody { items: vec![], over: false })).await.is_err());
        })
        .await;
        assert!(api.shared.dialogues.read().unwrap().is_empty(), "nothing is played");
        let of = |kind: &str, name: &str| Which { kind: kind.into(), name: name.into(), author: NARRATOR.into() };
        WHO.scope(as_(&[LEAD]), async {
            assert!(read("definitions", "lea").await.is_err(), "not in use");
            let Json(l) = list(State(api.clone())).await.unwrap();
            assert_eq!(l["items"].as_array().unwrap().len(), 2);
            let back = ReturnBody {
                kind: "definition".into(),
                name: "lea".into(),
                author: NARRATOR.into(),
                comment: "Trop long".into(),
            };
            send_back(State(api.clone()), Json(back)).await.unwrap();
        })
        .await;
        WHO.scope(as_(&[NARRATOR]), async {
            assert_eq!(read("definitions", "lea").await.unwrap()["proposal"]["comment"], "Trop long");
        })
        .await;
        WHO.scope(as_(&[LEAD]), async {
            // Asked in any order, the dialogue goes in before the character that names it.
            let items = vec![of("definition", "lea"), of("dialogue", "forgeron_minerai")];
            let Json(r) = publish(State(api.clone()), Json(PublishBody { items, over: false })).await.unwrap();
            assert_eq!(
                (r["published"].as_array().unwrap().len(), r["refused"].as_array().unwrap().len()),
                (2, 0),
                "{r}"
            );
            assert!(read("definitions", "lea").await.unwrap()["yaml"].as_str().unwrap().contains("saboté"));
        })
        .await;
        assert_eq!(api.shared.store.history("definition", "lea").await.unwrap()[0].author.as_deref(), Some(NARRATOR));
        assert!(api.shared.store.proposals(None).await.unwrap().is_empty());
        // A moderator reads the sheet without its backstage; the panel saving it for somebody does not erase it.
        WHO.scope(as_(&["moderator"]), async {
            let v = read("definitions", "lea").await.unwrap();
            assert!(!v.to_string().contains("saboté") && v["form"]["name"] == "Léa Morel");
        })
        .await;
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(crate::client::operator::ACTOR, "someone".parse().unwrap());
        WHO.scope(Who::owner(&headers), async {
            let mut form = read("definitions", "lea").await.unwrap()["form"].clone();
            assert!(form.get("backstage").is_none());
            form["llm"]["persona"] = json!("Docker fatigué");
            let (s, p) = content("definitions", "lea");
            let _ = content_save(s, p, body(json!({ "form": form, "base": 1 }))).await.unwrap();
        })
        .await;
        let kept = read("definitions", "lea").await.unwrap()["yaml"].to_string();
        assert!(kept.contains("saboté") && kept.contains("fatigué"));
    }

    /// A lead tries what a narrator proposes before it is in use; the secret behind a dodge is the narration's; once
    /// found out, a lead makes it known to all.
    #[tokio::test]
    async fn a_proposal_is_tried_and_its_secret_goes_from_one_player_to_the_world() {
        let api = api().await;
        let as_ = |name: &str, role: &str| Who::staff(&caller(name, &[role]));
        let line = |say: &str| {
            format!("format_version: 1\nid: puits\nstart: {{ match: [pompe], node: a }}\nnodes: {{ a: {{ say: {say}, end: true }} }}\n")
        };
        save(&api, Kind::Dialogue, "puits", &line("Ancienne."), None).await.unwrap();
        WHO.scope(as_("nadia", NARRATOR), save(&api, Kind::Dialogue, "puits", &line("Nouvelle."), None)).await.unwrap();
        let form = json!({ "format_version": 1, "name": "Léa Morel", "action_profile": ["take_a_walk"],
            "dialogues": ["puits"],
            "dodges": [{ "about": ["puits 7"], "say": "Connais pas.",
                "reveal": { "id": "puits_7", "when": ["trust >= 40"], "say": "C'était moi." } }] });
        let talk = |text: &str, more: Value| {
            let mut b = json!({ "form": form, "text": text });
            b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            talk_to_character(State(api.clone()), Json(serde_json::from_value(b).unwrap()))
        };
        WHO.scope(as_("line", LEAD), async {
            assert_eq!(talk("La pompe ?", json!({})).await.unwrap().0["say"], "Ancienne.");
            let theirs = json!({ "proposalsOf": "nadia" });
            assert_eq!(talk("La pompe ?", theirs).await.unwrap().0["say"], "Nouvelle.");
            assert_eq!(list(State(api.clone())).await.unwrap().0["items"][0]["form"]["id"], "puits");
            let friend = talk("Le puits 7 ?", json!({ "story": { "trust": 50 } })).await.unwrap().0;
            assert_eq!((&friend["say"], &friend["story"]["knows.puits_7"]), (&json!("C'était moi."), &json!(1.0)));
        })
        .await;
        WHO.scope(as_("paul", NARRATOR), async {
            assert!(talk("La pompe ?", json!({ "proposalsOf": "nadia" })).await.is_err(), "somebody else's");
        })
        .await;
        // In use, a moderator does not read the secret, and saving the sheet for somebody does not lose it.
        let portrait = |say: &str| {
            json!({ "format_version": 1, "of": { "title": "Second" }, "arc": [{ "title": "Se méfie" }],
                "dodges": [{ "about": ["puits 7"], "say": say,
                    "reveal": { "id": "puits_7", "when": ["trust >= 40"], "say": "C'était moi." } }] })
        };
        let yaml = serde_yaml::to_string(&portrait("Connais pas.")).unwrap();
        save(&api, Kind::Portrait, "second", &yaml, None).await.unwrap();
        let read = seen(Kind::Portrait, yaml.clone());
        assert_eq!(read, yaml);
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(crate::client::operator::ACTOR, "someone".parse().unwrap());
        WHO.scope(Who::owner(&headers), async {
            let read = seen(Kind::Portrait, yaml.clone());
            assert!(!read.contains("moi") && !read.contains("arc") && read.contains("Connais pas."), "{read}");
            let back = with_backstage(&api, Kind::Portrait, "second", &read.replace("Connais pas.", "Non.")).await;
            let back: Value = serde_yaml::from_str(&back.unwrap()).unwrap();
            assert_eq!(back, portrait("Non."));
            assert!(super::super::story::read(State(api.clone())).await.is_err());
        })
        .await;
        // Told to one player; then a lead makes it known to all, and only a lead.
        api.shared.store.keep_story(Uuid::new_v4(), "alice", "knows.puits_7", 1.0).await.unwrap();
        let publish_it = || {
            let b = serde_json::from_value(json!({ "text": "Le puits 7, c'était un sabotage.", "about": ["puits 7"] }));
            super::super::story::tell_all(State(api.clone()), Path("puits_7".into()), Json(b.unwrap()))
        };
        assert!(WHO.scope(as_("nadia", NARRATOR), publish_it()).await.is_err());
        let _ = WHO.scope(as_("line", LEAD), publish_it()).await.unwrap();
        let Json(s) = WHO.scope(as_("nadia", NARRATOR), super::super::story::read(State(api.clone()))).await.unwrap();
        let secret = &s["secrets"][0];
        assert_eq!((&secret["players"], &secret["public"]), (&json!(1), &json!(true)), "{s}");
        assert_eq!(secret["of"][0]["title"], "Second");
        let anybody = json!({ "form": { "format_version": 1, "name": "Zoé Vernier", "action_profile": ["take_a_walk"] },
            "text": "Et le puits 7 ?" });
        let b = serde_json::from_value(anybody).unwrap();
        let Json(v) = talk_to_character(State(api.clone()), Json(b)).await.unwrap();
        assert_eq!((&v["say"], &v["source"]), (&json!("Le puits 7, c'était un sabotage."), &json!("written")));
        super::super::story::untell(State(api.clone()), Path("puits_7".into())).await.unwrap();
        assert!(api.shared.board.world.read().unwrap().facts.is_empty());
    }

    /// Another version came in since the proposal was written: the lead is told, and says so to publish over it.
    #[tokio::test]
    async fn an_outdated_proposal_is_not_published_unknowingly() {
        let api = api().await;
        let portrait = |told: &str| format!("format_version: 1\nof: {{ title: Greffier }}\ntold: {told}\n");
        let narrator = Who::staff(&caller("nadia", &[NARRATOR]));
        WHO.scope(narrator, save(&api, Kind::Portrait, "greffier", &portrait("A"), None)).await.unwrap();
        save(&api, Kind::Portrait, "greffier", &portrait("B"), None).await.unwrap();
        assert_eq!(list(State(api.clone())).await.unwrap().0["items"][0]["outdated"], true);
        let ask = |over: bool| {
            let items = vec![Which { kind: "portrait".into(), name: "greffier".into(), author: "nadia".into() }];
            publish(State(api.clone()), Json(PublishBody { items, over }))
        };
        assert!(ask(false).await.unwrap().0["refused"][0]["why"].as_str().unwrap().contains("changed meanwhile"));
        assert_eq!(ask(true).await.unwrap().0["published"][0]["version"], 2);
        assert_eq!(api.shared.board.portraits.read().unwrap()["greffier"].told.as_deref(), Some("A"), "in use at once");
    }
}
