//! `npc-client` (`docs/NPC_CLIENT.md`): the brains of one or several NPCs on
//! their owner's machine, with the owner's model and memory. Everything the NPCs
//! do or perceive goes through the gateway, which holds their game sessions and
//! says which of them this token may play.

pub mod brain;
pub mod connect;
pub mod definition;
pub mod models;
pub mod routine;
pub mod store;

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use tokio::{task::JoinHandle, time};
use tracing::{Instrument, info, info_span, warn};
use uuid::Uuid;

use crate::{
    error::{NpcError, Result},
    events::EventSink,
    gateway::{
        control::{ClientMessage, PROTOCOL_VERSION, RosterNpc, ServerMessage},
        link::Link,
    },
    llm::{LlmRuntime, LlmSettings},
};
use definition::Definition;

const RETRY: Duration = Duration::from_secs(5);
/// How often the token's NPCs are asked for again.
const ROSTER_EVERY: Duration = Duration::from_secs(60);
const ROSTER_TIMEOUT: Duration = Duration::from_secs(10);
/// An NPC turned away is left alone this long.
const AFTER_REFUSAL: Duration = Duration::from_secs(300);
/// Between two arrivals, so a large token does not enter all at once.
const STAGGER: Duration = Duration::from_millis(500);

pub struct ClientConfig {
    pub llm: LlmSettings,
    /// Tried in order: `https://` (WebTransport), `ws(s)://`.
    pub gateway_urls: Vec<String>,
    /// Accept any certificate on WebTransport (development only).
    pub wt_insecure: bool,
    pub key: String,
    /// The client's store (`client.sqlite`: notes, roles), and the old JSON
    /// memory files taken in from there.
    pub memory_dir: PathBuf,
    /// Role templates (`config/roles.yaml`): set, the NPCs without a definition
    /// are given a role by the client, as the service did (house client).
    pub roles: Option<PathBuf>,
    /// The roles' shift patterns (`config/schedules.yaml`).
    pub schedules: PathBuf,
    /// Minds (`config/minds/*.yaml`), by file name.
    pub minds: PathBuf,
    /// Dialogue trees (`config/dialogues/*.yaml`), by their id.
    pub dialogues: PathBuf,
    /// A model of its own for some NPCs (`config/models.yaml`); absent = none.
    pub models: PathBuf,
}

/// Every dialogue of `dir`, by its id.
pub fn load_dialogues(dir: &std::path::Path) -> Result<HashMap<String, Arc<crate::dialogue::Dialogue>>> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(out) };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("yaml") {
            continue;
        }
        let d = crate::dialogue::Dialogue::load(&path.to_string_lossy())?;
        if out.contains_key(&d.id) {
            return Err(NpcError::Config(format!("{}: a second dialogue '{}'", path.display(), d.id)));
        }
        out.insert(d.id.clone(), Arc::new(d));
    }
    Ok(out)
}

/// Every mind of `dir`, checked: the actions they run exist.
pub fn load_minds(dir: &std::path::Path) -> Result<HashMap<String, Arc<crate::mind::Mind>>> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(out) };
    let spec: crate::npc::spec::NpcSpec = serde_json::from_value(serde_json::json!({ "uuid": "" }))?;
    let known: Vec<&str> = crate::actions::ActionRegistry::catalogue(&spec, None).iter().map(|a| a.name()).collect();
    for e in entries.flatten() {
        let path = e.path();
        let (Some(name), Some("yaml")) = (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|s| s.to_str())) else {
            continue;
        };
        let mind = crate::mind::Mind::load(&path.to_string_lossy())?;
        if let Some(a) = mind.actions().into_iter().find(|a| !known.contains(a)) {
            return Err(NpcError::Config(format!("{}: unknown action '{a}'", path.display())));
        }
        out.insert(name.to_string(), Arc::new(mind));
    }
    Ok(out)
}

/// The definition an NPC is played with: its own, else the one for all.
pub fn definition_for<'a>(defs: &'a [Definition], npc: &RosterNpc) -> Option<&'a Definition> {
    let id = npc.id.to_string();
    defs.iter()
        .find(|d| d.npc.as_deref().is_some_and(|n| n == id || n == npc.name))
        .or_else(|| defs.iter().find(|d| d.npc.is_none()))
}

/// Play the token's NPCs. Returns only when the gateway refuses the token.
///
/// An NPC with a definition here is played on it. Without one, it is given a
/// role if the client has role templates (`roles`), and not played otherwise.
/// What the client knows of its NPCs stays in its own store.
pub async fn run(cfg: ClientConfig, defs: Vec<Definition>) -> Result<()> {
    let store = Arc::new(store::Store::open(&cfg.memory_dir.join("client.sqlite")).await?);
    store.import_json(&cfg.memory_dir).await?;
    let roles = match &cfg.roles {
        Some(p) => Some(Arc::new(crate::roles::RoleTemplates::load(&p.to_string_lossy())?)),
        None => None,
    };
    let schedule = match std::fs::read_to_string(&cfg.schedules) {
        Ok(text) => crate::schedule::Schedule::from_yaml(&text).map_err(|e| NpcError::Config(format!("{}: {e}", cfg.schedules.display())))?,
        Err(_) if roles.is_none() => crate::schedule::Schedule::empty(),
        Err(e) => return Err(NpcError::Config(format!("{}: {e}", cfg.schedules.display()))),
    };
    let minds = load_minds(&cfg.minds)?;
    // A player's definition may only use what a client may run.
    for d in &defs {
        let Some(name) = &d.mind else { continue };
        let m = minds.get(name).ok_or_else(|| NpcError::Config(format!("{}: no mind '{name}' in {}", d.name, cfg.minds.display())))?;
        if let Some(a) = m.actions().into_iter().find(|a| !definition::ACTIONS.contains(a)) {
            return Err(NpcError::Config(format!("{}: mind '{name}' runs '{a}', not available in the client", d.name)));
        }
    }
    let dialogues = load_dialogues(&cfg.dialogues)?;
    let named = defs.iter().flat_map(|d| &d.dialogues).chain(minds.values().flat_map(|m| &m.dialogues));
    for id in named {
        if !dialogues.contains_key(id) {
            return Err(NpcError::Config(format!("no dialogue '{id}' in {}", cfg.dialogues.display())));
        }
    }
    info!(minds = minds.len(), dialogues = dialogues.len(), "minds and dialogues loaded");
    // Every model server named must exist: a typo would leave an NPC silent.
    for d in &defs {
        cfg.llm
            .check_provider(d.llm.as_ref().and_then(|l| l.provider.as_deref()))
            .map_err(|e| NpcError::Config(format!("{}: {e}", d.name)))?;
    }
    if let Some(r) = &roles {
        for (role, config) in [("storekeeper", &r.storekeeper.action_config), ("villager", &r.villager.action_config)] {
            let p = config.pointer("/llm/provider").and_then(|v| v.as_str());
            cfg.llm.check_provider(p).map_err(|e| NpcError::Config(format!("role {role}: {e}")))?;
        }
    }
    let models = models::Models::load(&cfg.models, &cfg.llm)?;
    if !models.is_empty() {
        info!(npcs = models.len(), "models of their own");
    }
    let shared = Arc::new(brain::Shared {
        store: Arc::clone(&store),
        roles,
        schedule: Arc::new(schedule),
        workforce: Default::default(),
        minds,
        dialogues,
        social: Default::default(),
        models,
    });
    let llm = LlmRuntime::from_settings(
        &cfg.llm,
        Some(Arc::clone(&store) as Arc<dyn crate::llm::MemoryStore>),
        EventSink::log(),
    );
    let cfg = Arc::new(cfg);
    let mut playing: HashMap<Uuid, Playing> = HashMap::new();
    let mut undefined: Vec<Uuid> = Vec::new();
    loop {
        let (npcs, max) = match roster(&cfg).await {
            Ok(r) => r,
            Err(e @ NpcError::Forbidden(_)) => return Err(e),
            Err(e) => {
                warn!(error = %e, "gateway unreachable");
                time::sleep(RETRY).await;
                continue;
            }
        };
        // Gone from the token: the gateway has closed them already.
        playing.retain(|id, _| npcs.iter().any(|n| n.id == *id));
        for npc in npcs {
            if playing.get(&npc.id).is_some_and(|p| !p.0.is_finished()) {
                continue;
            }
            let source = match definition_for(&defs, &npc) {
                Some(def) => {
                    // Off its hours, it has no business in game.
                    let off = def.schedule.as_ref().is_some_and(|t| {
                        routine::Routine::new(t, &def.action_profile).may_leave(routine::Clock::new(npc.clock).now())
                    });
                    if off {
                        continue;
                    }
                    let mut def = def.clone();
                    if def.npc.is_none() {
                        // One definition for several: each keeps its own name.
                        def.name = npc.name.clone();
                    }
                    brain::Source::Defined(Box::new(def))
                }
                None if shared.roles.is_some() => {
                    // Off its shift by its role: not now.
                    if off_shift(&shared, &npc).await {
                        continue;
                    }
                    brain::Source::Assigned
                }
                None => {
                    if !undefined.contains(&npc.id) {
                        warn!(npc = %npc.name, id = %npc.id, "no definition for this NPC; not played");
                        undefined.push(npc.id);
                    }
                    continue;
                }
            };
            let assigned = matches!(source, brain::Source::Assigned);
            info!(npc = %npc.name, max, assigned, "playing");
            let brain = brain::Brain {
                npc: npc.id,
                name: npc.name.clone(),
                source,
                llm: llm.clone(),
                shared: Arc::clone(&shared),
            };
            // Named and keyed like the service's runtimes, so the lines of each
            // NPC are told apart (`logs`).
            let span = info_span!("npc", id = %npc.id, name = %npc.name);
            let task = tokio::spawn(play(Arc::clone(&cfg), brain).instrument(span));
            playing.insert(npc.id, Playing(task));
            time::sleep(STAGGER).await;
        }
        time::sleep(ROSTER_EVERY).await;
    }
}

struct Playing(JoinHandle<()>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn open(cfg: &ClientConfig) -> Result<Link<ServerMessage, ClientMessage>> {
    let mut last = NpcError::Config("no gateway URL".into());
    for url in &cfg.gateway_urls {
        match connect::open(url, cfg).await {
            Ok(l) => return Ok(l),
            Err(e) => {
                warn!(%url, error = %e, "gateway unreachable");
                last = e;
            }
        }
    }
    Err(last)
}

/// Off its role's shift now (the NPC's own time, from the roster's clock).
async fn off_shift(shared: &brain::Shared, npc: &RosterNpc) -> bool {
    let Ok(Some(a)) = shared.store.assignment(npc.id).await else { return false };
    let Some(pattern) = shared.fields(&a).and_then(|f| f.schedule) else { return false };
    let now = routine::Clock::new(npc.clock).now();
    shared.schedule.activity_at(&pattern, now) == Some(crate::schedule::Activity::Off)
}

async fn roster(cfg: &ClientConfig) -> Result<(Vec<RosterNpc>, u32)> {
    let mut link = open(cfg).await?;
    let hello = ClientMessage::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: PROTOCOL_VERSION,
        capabilities: Vec::new(),
        key: cfg.key.clone(),
        npc: None,
    };
    let lost = || NpcError::WebSocket("no roster from the gateway".into());
    link.tx.send(hello).await.map_err(|_| lost())?;
    match time::timeout(ROSTER_TIMEOUT, link.rx.recv()).await {
        Ok(Some(ServerMessage::Roster { npcs, max_npcs })) => Ok((npcs, max_npcs)),
        Ok(Some(ServerMessage::Refused { reason })) => Err(NpcError::Forbidden(reason)),
        _ => Err(lost()),
    }
}

/// Play one NPC, reconnecting as needed.
async fn play(cfg: Arc<ClientConfig>, brain: brain::Brain) {
    loop {
        if let Ok(link) = open(&cfg).await {
            let end = brain.run(link, &cfg.key).await;
            // Out of game: its depot no longer counts on it (back in at its next session).
            brain.shared.workforce.remove_uuid(&brain.npc.to_string());
            match end {
                brain::End::Refused(reason) => {
                    warn!(%reason, "turned away by the gateway");
                    time::sleep(AFTER_REFUSAL).await;
                    // Back to the roster, which says whether it may still play.
                    return;
                }
                brain::End::Off => return,
                brain::End::Lost => warn!("gateway lost"),
            }
        }
        time::sleep(RETRY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_npc_has_its_own_definition_or_the_common_one() {
        let def = |npc: &str| {
            Definition::parse(&format!("format_version: 1\nname: D\naction_profile: []\n{npc}")).unwrap()
        };
        let id = Uuid::new_v4();
        let npc = RosterNpc {
            id,
            name: "Zoé Vernier".into(),
            clock: crate::gateway::control::GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 },
        };
        let own = [def(""), def(&format!("npc: {id}"))];
        assert_eq!(definition_for(&own, &npc).unwrap().npc, Some(id.to_string()));
        let named = [def("npc: Zoé Vernier"), def("")];
        assert!(definition_for(&named, &npc).unwrap().npc.is_some());
        let common = [def("npc: Autre"), def("")];
        assert!(definition_for(&common, &npc).unwrap().npc.is_none());
        assert!(definition_for(&[def("npc: Autre")], &npc).is_none());
    }
}

