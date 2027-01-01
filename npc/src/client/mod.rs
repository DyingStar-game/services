//! `npc-client` (`docs/NPC_CLIENT.md`): the brains of one or several NPCs on
//! their owner's machine, with the owner's model and memory. The client
//! declares the NPCs it plays (within its token's limit) and decides when they
//! play; everything they do or perceive goes through the gateway, which holds
//! their game sessions and moderates them.

pub mod api;
pub mod brain;
pub mod citizen;
pub mod companies;
pub mod connect;
pub mod content;
pub mod definition;
pub mod embodiment;
pub mod journal;
pub mod legacy;
pub mod llm_settings;
pub mod looks;
pub mod manage;
pub mod models;
pub mod operator;
pub mod overrides;
pub mod politics;
pub mod portrait;
pub mod routine;
pub mod service_http;
pub mod settlers;
pub mod shelter;
pub mod store;
pub mod tasks;
pub mod ties;
pub mod unheard;
pub mod who;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use tokio::{task::JoinHandle, time};
use tracing::{info, info_span, warn, Instrument};
use uuid::Uuid;

use crate::{
    error::{NpcError, Result},
    events::EventSink,
    gateway::{
        control::{ClientMessage, RosterNpc, ServerMessage},
        link::Link,
    },
    llm::{LlmRuntime, LlmSettings},
};
use definition::Definition;

const RETRY: Duration = Duration::from_secs(5);
/// How often the token's NPCs are asked for again.
const ROSTER_EVERY: Duration = Duration::from_secs(60);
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
    /// A certificate (PEM) the gateway's WebTransport is trusted by, beside the
    /// system's authorities (`NPC_GATEWAY_CA`: the cluster client, its gateway's own).
    pub wt_ca: Option<PathBuf>,
    /// The gateway's HTTP address (`NPC_GATEWAY_HTTP`), for what is not on its
    /// channel (`/gateway/legacy`); else derived from a `ws(s)://` address.
    pub gateway_http: Option<String>,
    pub key: String,
    /// The client's store (`client.sqlite`: notes, roles), and the old JSON
    /// memory files taken in from there.
    pub memory_dir: PathBuf,
    /// Its store elsewhere than `memory_dir` (`NPC_STORE_URL`): `postgres://…`, a
    /// database of its own (the client of the cluster: its pod keeps nothing).
    pub store_url: Option<String>,
    /// Role templates (`config/roles.yaml`): set, the NPCs without a definition
    /// are given a role by the client, as the service did (the cluster client).
    pub roles: Option<PathBuf>,
    /// The roles' shift patterns (`config/schedules.yaml`).
    pub schedules: PathBuf,
    /// Minds (`config/minds/*.yaml`), by file name.
    pub minds: PathBuf,
    /// Dialogue trees (`config/dialogues/*.yaml`), by their id: templates.
    pub dialogues: PathBuf,
    /// Definition templates (`config/client/*.yaml`), for the studio.
    pub definitions: PathBuf,
    /// A model of its own for some NPCs (`config/models.yaml`); absent = none.
    pub models: PathBuf,
    /// With role templates: how many NPCs it keeps for the roles (storekeepers,
    /// villagers), besides those of its definitions (`NPC_POPULATION`).
    pub population: u32,
    /// How many citizens of the crowds, the most spoken to, get an NPC for good (`NPC_SETTLERS`, `client::settlers`).
    pub settlers: u32,
    /// Its own API, for its owner (`client::api`); `None` = none.
    pub api: Option<api::ApiConfig>,
    /// universesimulator, to embody the notables it asks for (`NPC_USIM_*`); `None` = no notable.
    pub usim: Option<embodiment::UsimConfig>,
}

impl ClientConfig {
    /// Just enough to reach the gateway (the first-run check, `api::setup`).
    pub fn reaching(gateway_urls: Vec<String>, key: String, wt_insecure: bool) -> Self {
        Self {
            llm: LlmSettings::default(),
            gateway_urls,
            wt_insecure,
            wt_ca: None,
            gateway_http: None,
            key,
            memory_dir: PathBuf::from("memory"),
            store_url: None,
            roles: None,
            schedules: PathBuf::new(),
            minds: PathBuf::new(),
            dialogues: PathBuf::new(),
            definitions: PathBuf::new(),
            models: PathBuf::new(),
            population: 0,
            settlers: 0,
            api: None,
            usim: None,
        }
    }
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
        let (Some(name), Some("yaml")) =
            (path.file_stem().and_then(|s| s.to_str()), path.extension().and_then(|s| s.to_str()))
        else {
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

/// The definition an NPC is played with: the one that names it, else the one
/// it was declared for.
pub fn definition_for<'a>(
    defs: &'a [Definition],
    npc: &RosterNpc,
    declared: &HashMap<Uuid, String>,
) -> Option<&'a Definition> {
    let id = npc.id.to_string();
    defs.iter().find(|d| d.npc.as_deref().is_some_and(|n| n == id || n == npc.name)).or_else(|| {
        let key = declared.get(&npc.id)?;
        defs.iter().find(|d| d.npc.is_none() && d.owns(key))
    })
}

/// Keep the NPCs its definitions and its population ask for: declare the
/// missing ones, within the token's limit, and forget those no longer its own.
async fn keep_declared(
    m: &mut manage::Manager,
    shared: &brain::Shared,
    defs: &[Definition],
    population: u32,
) -> Result<()> {
    let held: HashSet<Uuid> = m.npcs.iter().map(|n| n.id).collect();
    let mut declared = shared.store.declared().await?;
    for (npc, _) in declared.iter().filter(|(n, _)| !held.contains(n)) {
        info!(%npc, "no longer this client's NPC: forgotten");
        shared.store.drop_npc(*npc).await?;
    }
    declared.retain(|(n, _)| held.contains(n));
    // NPCs kept under a definition's name in game (before keys): under its key now.
    for (npc, key) in declared.iter_mut() {
        if let Some(d) = defs.iter().find(|d| d.npc.is_none() && d.key() != key.as_str() && d.name == *key) {
            shared.store.declare(*npc, d.key()).await?;
            info!(%npc, definition = %d.key(), "declared NPC kept under its definition's key");
            *key = d.key().to_string();
        }
    }
    let mut room = (m.max as usize).saturating_sub(m.npcs.len());
    let mut names: HashSet<String> = m.npcs.iter().map(|n| n.name.clone()).collect();
    let mut wanted: Vec<(String, crate::npc::provision::Declaration)> = Vec::new();
    for d in defs.iter().filter(|d| d.npc.is_none()) {
        let want = d.count.unwrap_or(1) as usize;
        let have = declared.iter().filter(|(_, k)| d.owns(k)).count();
        for _ in have..want {
            let declaration = if d.numbered {
                let (first, last) = manage::numbered_name(d.name.trim(), |name| names.contains(name));
                names.insert(format!("{first} {last}"));
                crate::npc::provision::Declaration { first_name: Some(first), last_name: Some(last), planet: None }
            } else if want == 1 {
                let (first_name, last_name) = manage::split_name(&d.name);
                crate::npc::provision::Declaration { first_name, last_name, planet: None }
            } else {
                Default::default()
            };
            wanted.push((d.key().to_string(), declaration));
        }
    }
    if shared.roles.is_some() {
        let named =
            |n: &RosterNpc| defs.iter().any(|d| d.npc.as_deref().is_some_and(|x| x == n.id.to_string() || x == n.name));
        let for_roles = m.npcs.iter().filter(|n| !named(n) && !declared.iter().any(|(id, _)| *id == n.id)).count();
        for _ in for_roles..population as usize {
            wanted.push((String::new(), Default::default()));
        }
    }
    for (definition, declaration) in wanted {
        if room == 0 {
            warn!(max = m.max, "the token's limit is reached: some NPCs are not declared");
            break;
        }
        match m.declare(declaration).await {
            Ok(npc) => {
                info!(npc = %npc.name, id = %npc.id, definition = %definition, "NPC declared");
                if !definition.is_empty() {
                    shared.store.declare(npc.id, &definition).await?;
                }
                m.npcs.push(npc);
                room -= 1;
            }
            Err(e) => {
                warn!(error = %e, definition = %definition, "NPC not declared");
                // Its name is taken or refused: the others still come. Anything else would fail them all.
                if !matches!(e, NpcError::Conflict(_) | NpcError::BadRequest(_)) {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Play the token's NPCs. Returns only when the gateway refuses the token.
///
/// An NPC with a definition here is played on it. Without one, it is given a
/// role if the client has role templates (`roles`), and not played otherwise.
/// What the client knows of its NPCs stays in its own store.
pub async fn run(cfg: ClientConfig, defs: Vec<Definition>) -> Result<()> {
    let store = Arc::new(store_of(&cfg).await?);
    crate::dialogue::set_unheard(Arc::new(unheard::Keep(Arc::clone(&store))));
    store.import_json(&cfg.memory_dir).await?;
    // The NPCs the service of `develop` played: their roles, shifts and places, once.
    legacy::take_over(&cfg, &store).await;
    // The language model: the environment's, with what the studio set over it.
    let mut cfg = cfg;
    if let Some(o) = store.llm_settings().await? {
        cfg.llm = o.over(&cfg.llm);
    }
    let roles = match &cfg.roles {
        Some(p) => Some(Arc::new(crate::roles::RoleTemplates::load(&p.to_string_lossy())?)),
        None => None,
    };
    // As edited since (`operator`), else the file.
    let schedule = match operator::kept_schedule(&store).await? {
        Some(file) => crate::schedule::Schedule::from_file(file),
        None => match std::fs::read_to_string(&cfg.schedules) {
            Ok(text) => crate::schedule::Schedule::from_yaml(&text)
                .map_err(|e| NpcError::Config(format!("{}: {e}", cfg.schedules.display())))?,
            Err(_) if roles.is_none() => crate::schedule::Schedule::empty(),
            Err(e) => return Err(NpcError::Config(format!("{}: {e}", cfg.schedules.display()))),
        },
    };
    let mut minds = load_minds(&cfg.minds)?;
    let mut dialogues = load_dialogues(&cfg.dialogues)?;
    // Its owner's behaviours (the studio's) over the shipped templates.
    content::overlay(&store, &mut dialogues, &mut minds).await?;
    // A player's definition may only use what a client may run.
    for d in &defs {
        let Some(name) = &d.mind else { continue };
        let m = minds
            .get(name)
            .ok_or_else(|| NpcError::Config(format!("{}: no mind '{name}' in {}", d.name, cfg.minds.display())))?;
        if let Some(a) = m.actions().into_iter().find(|a| !definition::ACTIONS.contains(a)) {
            return Err(NpcError::Config(format!("{}: mind '{name}' runs '{a}', not available in the client", d.name)));
        }
    }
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
    let now = crate::clock::unix_s() as i64;
    let journal = journal::Journal::new(store.journal(now - journal::NEWS_S).await?, now);
    let shared = Arc::new(brain::Shared {
        store: Arc::clone(&store),
        roles,
        schedule: std::sync::RwLock::new(Arc::new(schedule)),
        workforce: Default::default(),
        minds: std::sync::RwLock::new(minds),
        dialogues: std::sync::RwLock::new(dialogues),
        social: Default::default(),
        models,
        board: Board { journal, ..Default::default() },
        overrides: std::sync::RwLock::new(store.overrides().await?),
    });
    *shared.board.portraits.write().unwrap() = content::portraits(&store).await?;
    *shared.board.world.write().unwrap() = Arc::new(crate::dialogue::story::World::new(store.world_facts().await?));
    *shared.board.llm.write().unwrap() = cfg.llm.clone();
    let runtime = |s: &LlmSettings| {
        LlmRuntime::from_settings(s, Some(Arc::clone(&store) as Arc<dyn crate::llm::MemoryStore>), EventSink::log())
    };
    let mut llm = runtime(&cfg.llm);
    *shared.board.llm_runtime.write().unwrap() = llm.clone();
    *shared.board.tasks.lock().unwrap() = store.with_open_tasks().await?;
    let cfg = Arc::new(cfg);
    let base = defs;
    *shared.board.defs.write().unwrap() = Arc::new(current_definitions(&base, &shared).await);
    if let Some(a) = cfg.api.clone() {
        a.check()?;
        tokio::spawn(api::serve(a, Arc::clone(&cfg), Arc::clone(&shared)));
    }
    let mut playing: HashMap<Uuid, Playing> = HashMap::new();
    let mut embodiments = cfg.usim.as_ref().map(embodiment::Embodiments::new);
    let mut undefined: Vec<Uuid> = Vec::new();
    loop {
        // The studio changed the model: built again, and its NPCs taken back with it.
        if shared.board.llm_changed.swap(false, std::sync::atomic::Ordering::Relaxed) {
            let s = shared.board.llm.read().unwrap().clone();
            llm = runtime(&s);
            *shared.board.llm_runtime.write().unwrap() = llm.clone();
            info!(enabled = llm.is_some(), model = %s.default_model, "language model changed: its NPCs start again with it");
            playing.clear();
        }
        let mut m = match manage::Manager::open(&cfg).await {
            Ok(m) => m,
            Err(e @ NpcError::Forbidden(_)) => return Err(e),
            Err(e) => {
                warn!(error = %e, "gateway unreachable");
                shared.board.unreachable.store(true, std::sync::atomic::Ordering::Relaxed);
                time::sleep(RETRY).await;
                continue;
            }
        };
        shared.board.unreachable.store(false, std::sync::atomic::Ordering::Relaxed);
        let mut all = current_definitions(&base, &shared).await;
        // The notables universesimulator asks bodies for: one NPC each, played on a definition built from them.
        if let Some(e) = embodiments.as_mut() {
            let mind = shared.minds.read().unwrap().contains_key("villager").then_some("villager");
            let playing_now: HashSet<Uuid> =
                playing.iter().filter(|(_, p)| !p.0.is_finished()).map(|(id, _)| *id).collect();
            let notables = e.round(&mut m, &shared.store, &playing_now, mind).await;
            let mut who = shared.board.who.write().unwrap();
            who.values_mut().for_each(|v| v.head = None);
            for (post, id) in notables.iter().filter_map(|d| Some((d.post.as_ref()?, d.npc.as_ref()?))) {
                let named = m.npcs.iter().find(|n| n.id.to_string() == **id);
                if let (Some(village), Some(npc)) = (&post.heads, named) {
                    who.entry(village.clone()).or_default().head = Some((post.title.clone(), npc.name.clone()));
                }
            }
            drop(who);
            all.extend(notables);
        }
        let watched = shared.board.watched.lock().unwrap().clone();
        let (settled, told) = settlers::round(&mut m, &shared.store, &watched, cfg.settlers).await;
        {
            // The latest they spoke to last: what it says of its village is the freshest.
            let mut who = shared.board.who.write().unwrap();
            for lent in told.iter().flat_map(|t| &t.met) {
                who::Village::learn(&mut who, lent);
            }
        }
        all.extend(settled);
        {
            let now = crate::clock::unix_s() as i64;
            shared.board.journal.refresh(now);
            if let Some(e) = embodiments.as_mut() {
                e.follow_events(&shared, &village_times(&all, &m.npcs)).await;
            }
            let who = shared.board.who.read().unwrap().clone();
            for (village, v) in &who {
                for (title, name) in v.holders() {
                    shared.happened(journal::Entry::office(village, &title, &name, now), now).await;
                }
            }
        }
        if let (Some(e), Some(told)) = (embodiments.as_mut(), told) {
            e.tell(told).await;
        }
        let defs = Arc::new(all);
        *shared.board.defs.write().unwrap() = Arc::clone(&defs);
        if let Err(e) = keep_declared(&mut m, &shared, &defs, cfg.population).await {
            warn!(error = %e, "cannot keep its NPCs declared");
        }
        let (npcs, max) = (std::mem::take(&mut m.npcs), m.max);
        drop(m);
        *shared.board.roster.lock().unwrap() = (npcs.clone(), max);
        let declared: HashMap<Uuid, String> = shared.store.declared().await.unwrap_or_default().into_iter().collect();
        let paused = shared.store.paused().await.unwrap_or_default();
        // A task given with `forceOnline` brings it in even off its hours.
        let forced = shared.store.forced_online().await.unwrap_or_default();
        // Gone from the token, barred now, or paused by its owner: out of game.
        playing.retain(|id, _| npcs.iter().any(|n| n.id == *id && n.may_play) && !paused.contains(id));
        for npc in npcs.into_iter().filter(|n| n.may_play && !paused.contains(&n.id)) {
            if playing.get(&npc.id).is_some_and(|p| !p.0.is_finished()) {
                continue;
            }
            let source = match definition_for(&defs, &npc, &declared) {
                Some(def) => {
                    // A citizen asleep is in the crowd's keeping.
                    let asleep = def.citizen.as_ref().and_then(|c| c.day).is_some_and(|d| {
                        d.phase(routine::Clock::new(npc.clock).now().hour_f, npc.clock.rotation_h)
                            == citizen::Phase::Night
                    });
                    if asleep && !forced.contains(&npc.id) {
                        continue;
                    }
                    // Off its hours, it has no business in game.
                    let off = def.schedule.as_ref().is_some_and(|t| {
                        routine::Routine::new(t, &def.action_profile).may_leave(routine::Clock::new(npc.clock).now())
                    });
                    if off && !forced.contains(&npc.id) {
                        continue;
                    }
                    let mut def = def.clone();
                    if def.npc.is_none() {
                        // One definition for several: each keeps its own name.
                        def.name = npc.name.clone();
                    }
                    brain::Source::Defined(Box::new(def))
                }
                None if shared.roles.is_some() && !declared.contains_key(&npc.id) => {
                    // Off its shift by its role: not now.
                    if !forced.contains(&npc.id) && off_shift(&shared, &npc).await {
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
        playing.retain(|_, p| !p.0.is_finished());
        *shared.board.playing.lock().unwrap() = playing.keys().copied().collect();
        shared.board.lives.lock().unwrap().retain(|id, _| playing.contains_key(id));
        shared.board.watched.lock().unwrap().retain(|id| playing.contains_key(id));
        shared.board.talks.lock().unwrap().retain(|id, _| playing.contains_key(id));
        tokio::select! {
            _ = time::sleep(ROSTER_EVERY) => {}
            _ = shared.board.wake.notified() => {}
        }
    }
}

async fn store_of(cfg: &ClientConfig) -> Result<store::Store> {
    match &cfg.store_url {
        Some(url) => store::Store::open_url(url).await,
        None => store::Store::open(&cfg.memory_dir.join("client.sqlite")).await,
    }
}

/// Let one of its NPCs go for good: the gateway deletes it, the client forgets it.
pub async fn release(cfg: &ClientConfig, npc: Uuid) -> Result<()> {
    manage::Manager::open(cfg).await?.release(npc).await?;
    store_of(cfg).await?.drop_npc(npc).await
}

/// Hand an NPC to another client: a package (its memory, needs, promises, and
/// the gateway's transfer code) written to `file`. It stays this client's until
/// claimed. Returns how many minutes the code holds.
pub async fn export(cfg: &ClientConfig, npc: Uuid, file: &std::path::Path) -> Result<u64> {
    let package = export_package(cfg, &store_of(cfg).await?, npc).await?;
    std::fs::write(file, serde_json::to_vec_pretty(&package)?)?;
    Ok(crate::gateway::transfer::VALID.as_secs() / 60)
}

/// The package of an NPC handed to another client (its code included).
pub async fn export_package(cfg: &ClientConfig, store: &store::Store, npc: Uuid) -> Result<store::Package> {
    let mut m = manage::Manager::open(cfg).await?;
    let name = m
        .npcs
        .iter()
        .find(|n| n.id == npc)
        .map(|n| n.name.clone())
        .ok_or_else(|| NpcError::NotFound(format!("NPC {npc} of this token")))?;
    let code = m.export(npc).await?;
    store.package(npc, &name, &code).await
}

/// Take an NPC another client exported (`file`): the gateway moves it to this
/// client's token, its memory comes in. `definition`: the one it is played with
/// (without one, it gets a role, with role templates).
pub async fn import(cfg: &ClientConfig, file: &std::path::Path, definition: Option<&str>) -> Result<RosterNpc> {
    let package: store::Package = serde_json::from_slice(&std::fs::read(file)?)?;
    import_package(cfg, &store_of(cfg).await?, &package, definition).await
}

/// Take the NPC of a package another client exported.
pub async fn import_package(
    cfg: &ClientConfig,
    store: &store::Store,
    package: &store::Package,
    definition: Option<&str>,
) -> Result<RosterNpc> {
    if package.format_version != 1 {
        return Err(NpcError::BadRequest(format!("package format {} unknown", package.format_version)));
    }
    let npc = manage::Manager::open(cfg).await?.claim(&package.code).await?;
    if npc.id != package.npc {
        return Err(NpcError::Conflict("the code is for another NPC than the package".into()));
    }
    store.unpack(package).await?;
    if let Some(d) = definition {
        store.declare(npc.id, d).await?;
    }
    Ok(npc)
}

/// What the client's API shows and asks for (`client::api`), shared with its
/// main loop.
/// What time it is in the villages where somebody it plays lives.
fn village_times(defs: &[Definition], npcs: &[RosterNpc]) -> HashMap<String, journal::VillageTime> {
    let of = |d: &Definition| {
        let citizen = d.citizen.as_ref().map(|c| c.village.clone());
        let village = citizen.or_else(|| d.post.as_ref()?.heads.clone())?;
        let id = d.npc.as_ref()?;
        let clock = routine::Clock::new(npcs.iter().find(|n| n.id.to_string() == *id)?.clock);
        Some((village, journal::VillageTime { hour: clock.now().hour_f, rotation_h: clock.rotation_h() }))
    };
    defs.iter().filter_map(of).collect()
}

#[derive(Default)]
pub struct Board {
    /// The language model in force: the environment's, with the studio's over it.
    pub llm: std::sync::RwLock<LlmSettings>,
    /// Set by the studio: the model runtime is built again, its NPCs taken back.
    pub llm_changed: std::sync::atomic::AtomicBool,
    /// The model runtime the NPCs speak with now (its counters, for the dashboard).
    pub llm_runtime: std::sync::RwLock<Option<Arc<LlmRuntime>>>,
    /// The token's NPCs at the last roster, and how many it may hold.
    pub roster: std::sync::Mutex<(Vec<RosterNpc>, u32)>,
    /// The NPCs it plays now.
    pub playing: std::sync::Mutex<HashSet<Uuid>>,
    /// Their live state (goal, needs, what they know), while in game.
    pub lives: std::sync::Mutex<HashMap<Uuid, Arc<crate::npc::state::NpcState>>>,
    /// Their dialogues, which the studio updates while they play.
    pub talks: std::sync::Mutex<HashMap<Uuid, Arc<std::sync::Mutex<crate::dialogue::Dialogues>>>>,
    /// The citizens for good (`settlers`) a player has before them: they do not leave now.
    pub watched: std::sync::Mutex<HashSet<Uuid>>,
    /// Woken when something asks for a new round right away (a declaration…).
    pub wake: tokio::sync::Notify,
    /// The newest client the gateway announced (`NPC_CLIENT_LATEST`).
    pub latest_client: std::sync::Mutex<Option<String>>,
    /// The gateway did not answer at the last round.
    pub unreachable: std::sync::atomic::AtomicBool,
    /// The definitions it plays with now: those it was started with, and the
    /// studio's (`content`), read again at every round.
    pub defs: std::sync::RwLock<Arc<Vec<Definition>>>,
    /// The narration's portraits of the notables, by name (`portrait`).
    pub portraits: std::sync::RwLock<HashMap<String, Arc<portrait::Portrait>>>,
    /// What the whole world knows by now (`dialogue::story`).
    pub world: std::sync::RwLock<Arc<crate::dialogue::story::World>>,
    /// What happened in the villages lately (`journal`).
    pub journal: journal::Journal,
    /// Who is who in the villages, as everybody there knows (`who`).
    pub who: std::sync::RwLock<who::Directory>,
    /// The NPCs with an open manual task (`tasks`): their brains look for it.
    pub tasks: std::sync::Mutex<HashSet<Uuid>>,
    /// Tasks cancelled while running: their brains stop them.
    pub cancelled: std::sync::Mutex<HashSet<i64>>,
    /// NPCs whose role or overrides changed: their brains take them again.
    pub reconfigured: std::sync::Mutex<HashSet<Uuid>>,
}

/// The definitions it was started with, and over them (same name) the ones its
/// owner keeps in the studio; one that names what is not there is left out.
async fn current_definitions(base: &[Definition], shared: &brain::Shared) -> Vec<Definition> {
    let mut defs = base.to_vec();
    let Ok(kept) = shared.store.latest(content::Kind::Definition.key()).await else { return defs };
    for v in kept {
        let Some(yaml) = v.yaml else { continue };
        let Ok(d) = Definition::parse_as(&yaml, &v.name) else {
            warn!(definition = %v.name, "kept definition no longer valid; skipped");
            continue;
        };
        let minds = shared.minds.read().unwrap();
        let dialogues = shared.dialogues.read().unwrap();
        let missing = d
            .mind
            .iter()
            .find(|m| !minds.contains_key(*m))
            .or_else(|| d.dialogues.iter().find(|x| !dialogues.contains_key(*x)));
        if let Some(m) = missing {
            warn!(definition = %v.name, missing = %m, "kept definition names what is not there; skipped");
            continue;
        }
        drop((minds, dialogues));
        // The studio's version of a file's definition takes its place.
        defs.retain(|x| x.key() != d.key());
        if let Some(other) = defs.iter().find(|x| x.npc.is_none() && d.npc.is_none() && x.name == d.name) {
            warn!(definition = %d.key(), other = %other.key(), name = %d.name, "two definitions with one name in game; skipped");
            continue;
        }
        defs.push(d);
    }
    defs
}

struct Playing(JoinHandle<()>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) async fn open(cfg: &ClientConfig) -> Result<Link<ServerMessage, ClientMessage>> {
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
    let Some(pattern) = shared.fields(npc.id, &a).and_then(|f| f.schedule) else { return false };
    let now = routine::Clock::new(npc.clock).now();
    shared.schedule().activity_at(&pattern, now) == Some(crate::schedule::Activity::Off)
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
    fn an_npc_has_the_definition_that_names_it_or_it_was_declared_for() {
        let def = |name: &str, npc: &str| {
            Definition::parse(&format!("format_version: 1\nname: {name}\naction_profile: []\n{npc}")).unwrap()
        };
        let id = Uuid::new_v4();
        let npc = RosterNpc {
            id,
            name: "Zoé Vernier".into(),
            clock: crate::gateway::control::GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 },
            may_play: true,
        };
        let none = HashMap::new();
        let own = [def("D", ""), def("D", &format!("npc: {id}"))];
        assert_eq!(definition_for(&own, &npc, &none).unwrap().npc, Some(id.to_string()));
        let named = [def("D", "npc: Zoé Vernier"), def("D", "")];
        assert!(definition_for(&named, &npc, &none).unwrap().npc.is_some());
        let mine = [def("Autre", "npc: Autre"), def("Gardes", "count: 3")];
        assert!(definition_for(&mine, &npc, &none).is_none(), "declared for none");
        let declared = HashMap::from([(id, "Gardes".to_string())]);
        assert_eq!(definition_for(&mine, &npc, &declared).unwrap().name, "Gardes");
        assert!(Definition::parse("format_version: 1\nname: D\naction_profile: []\nnpc: X\ncount: 2").is_err());
    }

    #[test]
    fn a_character_owns_the_npcs_kept_under_its_key_or_its_former_name_key() {
        let d = Definition::parse_as("format_version: 1\nname: Maija Walter\naction_profile: []\n", "maija").unwrap();
        assert_eq!(d.key(), "maija");
        assert!(d.owns("maija") && d.owns("Maija Walter"), "kept before keys, under its name");
        assert!(!d.owns("autre"));
        // Renamed in game, it keeps its NPCs: they are under its key.
        let renamed =
            Definition::parse_as("format_version: 1\nname: Maija Durand\naction_profile: []\n", "maija").unwrap();
        assert!(renamed.owns("maija"));
        let bare = Definition::parse("format_version: 1\nname: Zoé\naction_profile: []\n").unwrap();
        assert_eq!(bare.key(), "Zoé", "without a file: its name");
    }
}
