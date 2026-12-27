//! The NPC's brain: perception comes from the gateway, the service's own
//! actions decide (dialogue, planner, strolls, depot work), and what they send
//! leaves as typed acts. Same arbitration as in the service.
//!
//! Two sources of what the NPC is: a definition of its owner's, or a role the
//! client gives it itself at its first spawn (storekeeper of its village, or
//! villager), from the same templates and schedules as the service's — the
//! cluster client plays the project's NPCs that way (`docs/MIGRATION_CLIENT_CLUSTER.md`).
//! Everything the client knows of its NPCs stays in its own store.

use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

use rand::{rngs::StdRng, SeedableRng};
use serde_json::{json, Value};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time,
};
use tracing::{debug, info, warn, Instrument};
use uuid::Uuid;

use super::{
    citizen::{self, Lent, Phase},
    definition::Definition,
    journal, looks, portrait,
    routine::{Clock, Routine},
    settlers,
    shelter::{self, Shelter},
    store::{Assignment, Store},
    ties, who,
};
use crate::{
    actions::{
        follow_player::{FOLLOW_TARGET_KEY, INSIST_KEY},
        ActionContext, ActionRegistry,
    },
    depot::{DepotRole, DepotWorkforce},
    dialogue::story,
    gateway::{
        act::Act,
        body::remember_home,
        control::{AckResult, ClientMessage, QueryKind, ServerMessage, PROTOCOL_VERSION},
        exec,
        gate::{Gate, Perceived, Situation},
        link::Link,
        now_s,
        order::{Order, OrderKind},
        skill::Desk,
        slot::Moderation,
        view::Mirror,
    },
    horizon::client::HorizonSender,
    llm::{LlmConfig, LlmRuntime},
    mind::{
        agent::{Agent, Next},
        plan::Planned,
        Mind,
    },
    npc::{
        spec::{NpcSpec, PlaceWhereWork},
        state::{NpcState, NpcStatus},
    },
    roles::{Depot, RoleFields, RoleTemplates},
    schedule::{Activity, Schedule},
    world::{
        alarm::{self, Alarm},
        view::WorldView,
    },
    world_data::WorldData,
};

/// When an NPC is given its look, after it came in game: the game server makes its body some seconds later (at 2 s the look
/// was lost), longer when many come together, hence twice.
const DRESS_AT: [Duration; 2] = [Duration::from_secs(15), Duration::from_secs(120)];
const TICK: Duration = Duration::from_millis(200);
const STATE_EVERY: Duration = Duration::from_secs(10);
const STATS_EVERY: Duration = Duration::from_secs(30);
/// Let the view fill before acting on it.
const SETTLE: Duration = Duration::from_secs(5);
/// The gateway beats every 10 s.
const SILENT: Duration = Duration::from_secs(45);
/// How far a cargo_depot may be to count as the village's warehouse (as the service).
const DEPOT_RANGE_M: f64 = 2_000.0;
/// A mind weighs its goals this often.
const MIND_EVERY: Duration = Duration::from_secs(1);
/// Its needs are kept this often (and when it leaves).
const NEEDS_EVERY: Duration = Duration::from_secs(60);
/// What it knows of itself from the game's services is read again this often.
const KNOW_EVERY: Duration = Duration::from_secs(120);
/// Friend requests are accepted from this sociability on (`trait.sociable`).
const ACCEPTS_FRIENDS_FROM: f64 = 0.4;

/// The village's siren is listened for this often.
const ALARM_EVERY: Duration = Duration::from_secs(1);

/// What the NPC is played on.
pub enum Source {
    /// Its owner's definition.
    Defined(Box<Definition>),
    /// A role the client gives it (`Shared::roles`).
    Assigned,
}

/// What the brains of one client share.
pub struct Shared {
    /// The NPCs' notes and roles.
    pub store: Arc<Store>,
    /// Role templates (`config/roles.yaml`): set, the NPCs without a definition
    /// are given a role.
    pub roles: Option<Arc<RoleTemplates>>,
    /// Shift patterns (`config/schedules.yaml`, or as edited since: `client::operator`)
    /// of the roles; swapped whole when edited.
    pub schedule: std::sync::RwLock<Arc<Schedule>>,
    /// Who works at which depot, for the reception election (as the service).
    pub workforce: DepotWorkforce,
    /// Minds by name (`config/minds/<name>.yaml`): a definition's `mind:`, or
    /// the role's own (`villager`, `storekeeper`).
    pub minds: std::sync::RwLock<HashMap<String, Arc<Mind>>>,
    /// Dialogue trees by id (`config/dialogues/<id>.yaml`).
    pub dialogues: std::sync::RwLock<HashMap<String, Arc<crate::dialogue::Dialogue>>>,
    /// Who invited whom to talk, among its NPCs.
    pub social: Arc<crate::mind::social::Social>,
    /// A model of its own for some NPCs (`config/models.yaml`).
    pub models: super::models::Models,
    /// What the client's API shows (`client::api`).
    pub board: super::Board,
    /// What was set by hand for some NPCs over their role (`client::overrides`).
    pub overrides: std::sync::RwLock<HashMap<Uuid, serde_json::Map<String, Value>>>,
}

impl Shared {
    /// Something happened in a village: news from now on, kept when it was not known.
    pub async fn happened(&self, e: journal::Entry, now: i64) {
        let Some(e) = self.board.journal.add(e, now) else { return };
        info!(village = %e.village, kind = e.kind.name(), id = %e.id, "in the village's journal");
        if let Err(e) = self.store.keep_entry(&e).await {
            warn!(error = %e, "an entry of the journal is not kept");
        }
    }

    /// The shift patterns in force.
    pub fn schedule(&self) -> Arc<Schedule> {
        Arc::clone(&self.schedule.read().unwrap())
    }

    /// What NPC `npc`'s role makes of it, with what was set by hand over it.
    pub fn fields(&self, npc: Uuid, a: &Assignment) -> Option<RoleFields> {
        let mut f = self.role_fields(a)?;
        if let Some(o) = self.overrides.read().unwrap().get(&npc) {
            super::overrides::apply(&mut f, o);
        }
        Some(f)
    }

    /// What a role makes of an NPC.
    fn role_fields(&self, a: &Assignment) -> Option<RoleFields> {
        let roles = self.roles.as_ref()?;
        let schedule = self.schedule();
        let known = |p: String| schedule.has_pattern(&p).then_some(p);
        match (a.role.as_str(), &a.village, a.slot, &a.depot) {
            ("storekeeper", Some(village), Some(slot), Some(depot)) => {
                let planet = WorldData::shared().map(|w| w.config.planet.clone()).unwrap_or_default();
                let depot = Depot { id: depot.parse().ok()?, scenename: a.depot_scene.as_deref(), planet: &planet };
                Some(roles.storekeeper(village, slot, &depot, known(roles.storekeeper_schedule(slot))))
            }
            _ => Some(roles.villager(a.village.as_deref(), roles.villager.schedule.clone().and_then(known))),
        }
    }

    /// Give a role to an NPC that stands at `planet_pos` and sees `depots`, as
    /// the service does: a storekeeper slot of its Mining village while one is
    /// free and the warehouse is seen, else a villager. `None`: no templates.
    pub async fn assign(
        &self,
        npc: Uuid,
        planet_pos: crate::horizon::messages::Vec3,
        depots: &[crate::depot::DepotCandidate],
    ) -> crate::error::Result<Option<Assignment>> {
        let Some(roles) = &self.roles else { return Ok(None) };
        let wd = WorldData::shared();
        let village = wd.as_ref().and_then(|w| w.home_mining_village(planet_pos)).map(|v| v.name.clone());
        let dist = |d: &crate::depot::DepotCandidate| {
            let (a, b) = (d.planet_pos, planet_pos);
            ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
        };
        let depot = depots
            .iter()
            .map(|d| (d, dist(d)))
            .filter(|(_, m)| *m <= DEPOT_RANGE_M)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(d, _)| (d.uuid.to_string(), d.scenename.clone()));
        // A warehouse set by hand for its village wins over the nearest seen.
        let set = match &village {
            Some(v) => self.store.workplace(v).await?,
            None => None,
        };
        let depot = set.map(|w| (w.warehouse_id.to_string(), w.scenename)).or(depot);
        if village.is_some() && depot.is_none() {
            // Its warehouse is not seen yet: a villager this time, asked again next session.
            return Ok(Some(Assignment {
                role: "villager".into(),
                village,
                slot: None,
                depot: None,
                depot_scene: None,
            }));
        }
        let depot = depot.as_ref().map(|(d, s)| (d.as_str(), s.as_deref()));
        Ok(Some(self.store.assign(npc, village.as_deref(), roles.storekeeper_slots(), depot).await?))
    }
}

pub struct Brain {
    pub npc: Uuid,
    pub name: String,
    pub source: Source,
    pub llm: Option<Arc<LlmRuntime>>,
    pub shared: Arc<Shared>,
}

pub enum End {
    /// Off its hours and home: out of game until it is on again.
    Off,
    Lost,
    Refused(String),
}

struct Running {
    handle: JoinHandle<()>,
    name: &'static str,
}

/// A citizen for good asks for their place this often: refused while a player is near it.
const ASK_PLACE_EVERY: Duration = Duration::from_secs(20);
/// It does not leave for the crowd with a player this near (m).
const WATCHED_M: f64 = 40.0;
/// Its new position is told a moment after the place: its home is where it stands then.
const STAND_FOR: Duration = Duration::from_secs(5);

/// Whether a player (no NPC) is within `max` m, or somewhere unknown in view.
fn player_within(world: &WorldView, max: f64) -> bool {
    let me = world.my_global_position();
    world.players.iter().filter(|p| !p.is_npc && p.uuid != world.my_uuid).any(|p| {
        let at = world.resolve_global(p.position, p.parent_id.as_deref());
        me.zip(at).is_none_or(|(a, b)| ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt() < max)
    })
}

/// One game session as the brain lives it; dropping it stops what is in flight.
struct Life {
    id: Option<Uuid>,
    me: String,
    spec: NpcSpec,
    vehicles: bool,
    world: Arc<WorldView>,
    state: Arc<NpcState>,
    registry: Arc<ActionRegistry>,
    mirror: Mirror,
    since: Instant,
    /// Places the definition names, not seen yet: `(field, name)`.
    pending: Vec<(&'static str, String)>,
    slot: Option<Running>,
    chat: Option<JoinHandle<()>>,
    /// No role yet: one is given once its position is known.
    unassigned: bool,
    role: Option<DepotRole>,
    last_action: Option<&'static str>,
    /// Its mind, if it has one: it then decides instead of the priorities.
    mind: Option<MindLife>,
    /// A manual task under way (`client::tasks`): `(id, label, run)`.
    task: Option<(i64, String, JoinHandle<()>)>,
    /// The citizen of the background crowd whose place this body holds (the game server lends it), and the language
    /// model settings it had before, put back when it is handed back.
    lent: Option<Lent>,
    saved_llm: Option<Option<crate::llm::LlmConfig>>,
    /// Its own dialogues, while it speaks a notable's (their portrait has some).
    saved_talks: Option<crate::dialogue::Dialogues>,
    /// A citizen for good: when the game gave it their place, and when it was last asked for.
    placed: Option<Instant>,
    place_asked: Option<Instant>,
    /// Whose acquaintances its view has (`know_names`).
    names_of: Option<Uuid>,
    /// The look to give it (`client::looks`).
    look: Option<String>,
    /// How many times it was given ([`DRESS_AT`]).
    dressed: usize,
    /// The village's storm alarm, since when, and whether it warned the player it talked with of it.
    alarm: Option<(Alarm, Instant)>,
    alarm_read: Instant,
    /// The village it is in, when the alarm was last read.
    village: Option<String>,
    warned: bool,
    /// Sheltering from it (`client::shelter`).
    shelter: Option<Shelter>,
}

/// Where a service call's answer goes: `(status, body)`, or why it failed.
type Answer = oneshot::Sender<std::result::Result<(u16, Value), String>>;

/// A step under way: whether it got there, and whom it met.
type StepRun = JoinHandle<(bool, Option<String>)>;

/// A mind at work in one session.
struct MindLife {
    agent: Agent,
    /// Places it senses: those of the mind, and home (to leave the game from).
    places: Vec<String>,
    /// The role it has (`role.*` input).
    role: Option<String>,
    step: Option<(Planned, StepRun)>,
    /// Whom it met, for its chats.
    partner: Option<String>,
    last: Instant,
    saved: Instant,
    /// Its rules (`mind::rules`): what they saw, the urges they gave, what they
    /// have it say (spoken by the brain's loop), the lines already heard.
    watch: crate::mind::rules::Watch,
    urges: crate::mind::rules::Urges,
    to_say: Vec<(Option<String>, crate::mind::rules::Effect)>,
    heard_at: HashMap<String, Instant>,
}

impl MindLife {
    fn new(
        mind: Arc<Mind>,
        role: Option<String>,
        kept: Option<&HashMap<String, f64>>,
        seed: &str,
        traits: &std::collections::BTreeMap<String, f64>,
    ) -> Self {
        let mut places: Vec<String> = mind.places().into_iter().map(str::to_string).collect();
        if !places.iter().any(|p| p == "home") {
            places.push("home".into());
        }
        places.sort();
        let mut agent = Agent::new(mind).with_traits(seed, traits);
        if let Some(k) = kept {
            agent.restore(k);
        }
        Self {
            agent,
            places,
            role,
            step: None,
            partner: None,
            last: Instant::now(),
            saved: Instant::now(),
            watch: Default::default(),
            urges: Default::default(),
            to_say: Vec::new(),
            heard_at: HashMap::new(),
        }
    }
}

impl Life {
    fn halt(&mut self) {
        self.shelter = None;
        if let Some((_, _, h)) = self.task.take() {
            h.abort();
        }
        if let Some(r) = self.slot.take() {
            r.handle.abort();
        }
        if let Some((_, h)) = self.mind.as_mut().and_then(|m| m.step.take()) {
            h.abort();
        }
        if let Some(h) = self.chat.take() {
            h.abort();
        }
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        self.halt();
    }
}

#[derive(Default)]
struct Rtt(Vec<u128>);

impl Rtt {
    fn median_ms(&mut self) -> Option<u128> {
        self.0.sort_unstable();
        let m = self.0.get(self.0.len() / 2).copied();
        self.0.clear();
        m
    }
}

fn situation(m: &Moderation, held: bool, busy: bool, l: &Life) -> Situation {
    Situation { silenced: m.is_silenced(), held, busy, vehicles: l.vehicles }
}

/// Cancel the skills whose caller gave up (told to stop, held…).
async fn cancel_dropped(
    skills: &mut HashMap<u64, oneshot::Sender<Option<Value>>>,
    tx: &mpsc::Sender<ClientMessage>,
) -> bool {
    let dropped: Vec<u64> = skills.iter().filter(|(_, d)| d.is_closed()).map(|(id, _)| *id).collect();
    for act_id in dropped {
        skills.remove(&act_id);
        if tx.send(ClientMessage::Cancel { act_id }).await.is_err() {
            return false;
        }
    }
    true
}

impl Brain {
    pub async fn run(&self, mut link: Link<ServerMessage, ClientMessage>, key: &str) -> End {
        let npc = self.npc;
        let hello = ClientMessage::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            capabilities: ["act", "skill", "memory"].map(String::from).to_vec(),
            key: key.into(),
            npc: Some(npc),
        };
        if link.tx.send(hello).await.is_err() {
            return End::Lost;
        }
        // Silent until the gateway says otherwise.
        let moderation = Arc::new(Moderation::default());
        moderation.set_told_silent(true);
        let (out_tx, mut out_rx) = mpsc::channel::<Value>(64);
        let sender = HorizonSender::from_channel(out_tx).moderated(Arc::clone(&moderation));
        let (desk, mut calls, mut asks_rx) = Desk::with_services();
        let sender = sender.with_desk(Arc::clone(&desk));
        let mut asks: HashMap<u64, Answer> = HashMap::new();
        let mut call_id = 0u64;
        let mut skills: HashMap<u64, oneshot::Sender<Option<Value>>> = HashMap::new();

        let routine = match &self.source {
            Source::Defined(d) => d.schedule.as_ref().map(|t| Routine::new(t, &d.action_profile)),
            Source::Assigned => None,
        };
        // The role kept from an earlier session, if any.
        let mut fields = match &self.source {
            Source::Assigned => match self.shared.store.assignment(npc).await {
                Ok(a) => a.and_then(|a| self.shared.fields(npc, &a)),
                Err(e) => {
                    warn!(error = %e, "cannot read the NPC's role");
                    None
                }
            },
            Source::Defined(_) => None,
        };
        let mut kept = self.shared.store.needs(npc).await.ok().flatten();
        let mut promised = self.shared.store.promises(npc).await.unwrap_or_default();
        let mut feelings = self.shared.store.affinity(npc).await.unwrap_or_default();
        let mut clock: Option<Clock> = None;
        let mut activity = None;
        let mut life: Option<Life> = None;
        let mut held = false;
        let mut act_id = 0u64;
        let mut sent: HashMap<u64, Instant> = HashMap::new();
        let mut rtt = Rtt::default();
        let mut heard = time::Instant::now();
        let mut tick = time::interval(TICK);
        tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut state_tick = time::interval(STATE_EVERY);
        let mut stats_tick = time::interval(STATS_EVERY);
        let mut know_tick = time::interval(KNOW_EVERY);
        know_tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        let mut bytes = 0;
        let mut gate = Gate::default();
        let (mut blocked, mut refused_count) = (0u32, 0u32);
        loop {
            tokio::select! {
                _ = time::sleep_until(heard + SILENT) => return End::Lost,
                msg = link.rx.recv() => {
                    heard = time::Instant::now();
                    match msg {
                        None => return End::Lost,
                        Some(ServerMessage::Refused { reason }) => return End::Refused(reason),
                        Some(ServerMessage::Clock(c)) => clock = Some(Clock::new(c)),
                        Some(ServerMessage::Roster { .. } | ServerMessage::Answer { .. }) => return End::Lost,
                        Some(ServerMessage::Welcome { player_id, vehicles, latest_client }) => {
                            info!(%player_id, vehicles, "in game");
                            if latest_client.is_some() {
                                *self.shared.board.latest_client.lock().unwrap() = latest_client;
                            }
                            sent.clear();
                            skills.clear();
                            // Needs as kept: the last session's, else those saved before.
                            if let Some(l) = life.as_ref() {
                                if let Some(m) = l.mind.as_ref() {
                                    kept = Some(m.agent.snapshot());
                                }
                                promised = crate::mind::promise::pending(&l.state);
                                feelings = crate::mind::affinity::all(&l.state);
                            }
                            life = match self.begin(&player_id, vehicles, fields.as_ref(), kept.as_ref()) {
                                Ok(l) => {
                                    self.shared.board.lives.lock().unwrap().insert(self.npc, Arc::clone(&l.state));
                                    // Its word holds across sessions.
                                    crate::mind::promise::restore(&l.state, &promised);
                                    crate::mind::affinity::restore(&l.state, &feelings);
                                    Some(l)
                                }
                                Err(e) => return End::Refused(e.to_string()),
                            };
                        }
                        Some(ServerMessage::CallResult { call_id, status, body, error }) => {
                            if let Some(done) = asks.remove(&call_id) {
                                let _ = done.send(match error {
                                    Some(e) => Err(e),
                                    None => Ok((status, body.unwrap_or(Value::Null))),
                                });
                            }
                        }
                        Some(ServerMessage::Invited { from }) => {
                            // Another NPC, maybe another client's, comes to talk to it.
                            if let Some(l) = life.as_ref() {
                                debug!(%from, "invited to talk");
                                self.shared.social.invite(&from, &l.me);
                            }
                        }
                        Some(ServerMessage::OutOfGame) => {
                            warn!("out of game; the gateway is reconnecting");
                            life = None;
                            skills.clear();
                        }
                        Some(ServerMessage::Status { silenced, held: h }) => {
                            moderation.set_told_silent(silenced);
                            if held != h {
                                info!(held = h, "moderation");
                            }
                            held = h;
                            if let (true, Some(l)) = (held, life.as_mut()) {
                                l.halt();
                                l.state.set_status(NpcStatus::Idle);
                            }
                        }
                        Some(ServerMessage::View(d)) => {
                            if let Some(l) = life.as_mut() {
                                l.mirror.delta(&l.world, d);
                            }
                        }
                        Some(ServerMessage::Motion(m)) => {
                            if let Some(l) = life.as_mut() {
                                l.mirror.motion(&l.world, m);
                            }
                        }
                        Some(ServerMessage::ActResult { act_id, refused, outcome }) => {
                            if let Some(done) = skills.remove(&act_id) {
                                let _ = done.send(outcome);
                            }
                            if let Some(t) = sent.remove(&act_id) {
                                rtt.0.push(t.elapsed().as_millis());
                            }
                            if let Some(why) = refused {
                                refused_count += 1;
                                warn!(%why, "act refused by the gateway");
                            }
                        }
                        Some(ServerMessage::Order(o)) => {
                            let result = match &o.kind {
                                OrderKind::Dialogue { .. } => self.stage(&o, life.as_mut(), &sender).await,
                                _ => self.obey(&o).await,
                            };
                            let _ = link.tx.try_send(ClientMessage::Ack { result, order_id: o.order_id });
                        }
                        Some(ServerMessage::Query { query_id, kind, page, moderator }) => {
                            info!(%moderator, "moderation reads this NPC's memory");
                            let _ = link.tx.try_send(self.answer(query_id, kind, page).await);
                        }
                    }
                }
                Some(m) = out_rx.recv() => {
                    if held || life.is_none() {
                        continue;
                    }
                    let Some(act) = Act::from_message(&m) else {
                        warn!(message = %m, "not something a client may do; dropped");
                        continue;
                    };
                    let l = life.as_ref().expect("in game");
                    let now = situation(&moderation, held, !skills.is_empty(), l);
                    let bounds = Perceived { world: &l.world, bounds: exec::Live::new(&l.spec, &l.state, &l.world) };
                    if let Err(why) = gate.act(&act, &l.world, &bounds, &now) {
                        info!(?act, why, "not sent");
                        blocked += 1;
                        continue;
                    }
                    debug!(?act, "act");
                    act_id += 1;
                    sent.insert(act_id, Instant::now());
                    if link.tx.send(ClientMessage::Act { act_id, act }).await.is_err() {
                        return End::Lost;
                    }
                }
                Some(call) = calls.recv() => {
                    if held || life.is_none() {
                        continue;
                    }
                    // A skill given up must be over for this one to be taken.
                    if !cancel_dropped(&mut skills, &link.tx).await {
                        return End::Lost;
                    }
                    let l = life.as_ref().expect("in game");
                    let now = situation(&moderation, held, !skills.is_empty(), l);
                    if let Err(why) = gate.skill(&call.skill, &l.world, &now) {
                        // The caller is told it failed by dropping the call.
                        info!(skill = ?call.skill, why, "not sent");
                        blocked += 1;
                        continue;
                    }
                    info!(skill = ?call.skill, "skill asked");
                    act_id += 1;
                    skills.insert(act_id, call.done);
                    if link.tx.send(ClientMessage::Skill { act_id, skill: call.skill }).await.is_err() {
                        return End::Lost;
                    }
                }
                Some(ask) = asks_rx.recv() => {
                    call_id += 1;
                    asks.retain(|_, d| !d.is_closed());
                    asks.insert(call_id, ask.done);
                    if link.tx.send(ClientMessage::Call { call_id, call: ask.call }).await.is_err() {
                        return End::Lost;
                    }
                }
                _ = tick.tick() => {
                    if !cancel_dropped(&mut skills, &link.tx).await {
                        return End::Lost;
                    }
                    let Some(l) = life.as_mut() else { continue };
                    if held {
                        continue;
                    }
                    self.hear_alarm(l);
                    self.know_names(l).await;
                    self.know_stories(l).await;
                    // Lent to a citizen of the crowd: only talks, in their name, until handed back.
                    let lent = self.lent_tick(l);
                    if lent && citizen::is_parleur(&self.name) {
                        self.warn_of_storm(l, &sender).await;
                        let talk = citizen::LENT_ACTIONS.map(String::from).into_iter().collect();
                        self.think(l, &sender, Some(talk), DepotRole::Uncoordinated);
                        continue;
                    }
                    // A citizen for good: nothing before the game put it in their place, then a moment to stand there.
                    if let Some(c) = self.settler() {
                        if self.wait_for_place(l, &sender, c, lent).await {
                            continue;
                        }
                        // The game tells their day, which this definition was made without: played again with it.
                        let told = l.lent.as_ref().is_some_and(|now| now.day.is_some() && now.day != c.day);
                        if told && !l.state.in_conversation() && !player_within(&l.world, WATCHED_M) {
                            info!("their day is known now; taken again with it");
                            return End::Off;
                        }
                    } else if DRESS_AT.get(l.dressed).is_some_and(|t| l.since.elapsed() > *t) {
                        l.dressed += 1;
                        if let Some(appearance) = l.look.clone() {
                            debug!("given its look");
                            let _ = sender.act(&Act::SetAppearance { appearance }, &l.me).await;
                        }
                    }
                    // A task given by hand comes before its own life.
                    if self.manual_task(l, &sender).await {
                        continue;
                    }
                    // The siren of the village too.
                    if self.shelter_tick(l, &sender).await {
                        continue;
                    }
                    // A parleur nobody borrows has no life of its own: two of them chatted together, for nobody.
                    if citizen::is_parleur(&self.name) {
                        continue;
                    }
                    let now = clock.map(|c| c.now());
                    let mut allowed = None;
                    let mut role = DepotRole::Uncoordinated;
                    match &self.source {
                        Source::Defined(_) => {
                            if let (Some(r), Some(t)) = (&routine, now) {
                                allowed = r.allowed(t);
                                let a = r.activity(t);
                                if a != activity {
                                    activity = a;
                                    info!(day = t.day, hour = t.hour, activity = a.map(|a| a.key()), "hour of the timetable");
                                }
                                if r.may_leave(t) && l.state.status() == NpcStatus::AtHome {
                                    info!("home and off; leaving the game");
                                    return End::Off;
                                }
                            }
                            if let Some((day, t)) = self.settler().and_then(|c| c.day).zip(clock) {
                                let phase = day.phase(t.now().hour_f, t.rotation_h());
                                // In talk, whatever the hour: nobody walks out on somebody.
                                let talking = l.state.in_conversation();
                                let busy = talking || l.state.get(FOLLOW_TARGET_KEY).is_some();
                                let may = if busy { &["llm_turn", "follow_player"][..] } else { settlers::actions_of(phase) };
                                allowed = Some(may.iter().map(|a| a.to_string()).collect());
                                let home = phase == Phase::Night && l.state.status() == NpcStatus::AtHome;
                                if home && !talking && !player_within(&l.world, WATCHED_M) {
                                    info!("home for the night; of the crowd again");
                                    return End::Off;
                                }
                            }
                            // With a timetable, nothing is done before the time is known.
                            if routine.is_some() && now.is_none() {
                                continue;
                            }
                        }
                        Source::Assigned => {
                            // Its role or what was set by hand over it changed: taken now.
                            if self.shared.board.reconfigured.lock().unwrap().remove(&npc) {
                                match self.shared.store.assignment(npc).await {
                                    Ok(Some(a)) => {
                                        fields = self.shared.fields(npc, &a);
                                        if let Some(f) = &fields {
                                            info!(role = %a.role, village = ?a.village, slot = ?a.slot, "configuration changed");
                                            self.take_role(l, f);
                                        }
                                    }
                                    Ok(None) => {
                                        info!("role forgotten; given again");
                                        fields = None;
                                        l.unassigned = true;
                                        l.since = Instant::now();
                                    }
                                    Err(e) => warn!(error = %e, "cannot read the NPC's role"),
                                }
                            }
                            // First spawn: once it knows where it stands, it gets a role.
                            if l.unassigned && l.since.elapsed() >= SETTLE {
                                if let Some((pos, depots)) = crate::depot::seen_from_here(&l.world) {
                                    l.unassigned = false;
                                    match self.shared.assign(npc, pos, &depots).await {
                                        Ok(Some(a)) => {
                                            info!(role = %a.role, village = ?a.village, slot = ?a.slot, "role given");
                                            fields = self.shared.fields(npc, &a);
                                            if let Some(f) = &fields {
                                                self.take_role(l, f);
                                            }
                                        }
                                        Ok(None) => {}
                                        Err(e) => warn!(error = %e, "cannot give the NPC a role"),
                                    }
                                }
                            }
                            // Nothing is done before the time is known.
                            let Some(t) = now else { continue };
                            let schedule = self.shared.schedule();
                            if let Some(pattern) = l.spec.schedule.clone().filter(|p| schedule.has_pattern(p)) {
                                let s = &schedule;
                                allowed = s.allowed_actions_at(&pattern, t);
                                let a = s.activity_at(&pattern, t);
                                if a != activity {
                                    activity = a;
                                    info!(day = t.day, hour = t.hour, activity = a.map(|a| a.key()), "hour of the schedule");
                                }
                                // Off shift and settled at home: no business in game.
                                if a == Some(Activity::Off) && l.state.status() == NpcStatus::AtHome {
                                    info!("off shift and home; leaving the game");
                                    return End::Off;
                                }
                                role = crate::depot::role_now(
                                    &l.world,
                                    l.spec.place_where_work.as_ref().map(|w| w.uuid.as_str()),
                                    &l.me,
                                    &self.shared.workforce,
                                    s,
                                    t,
                                );
                            }
                            if l.role != Some(role) && l.spec.place_where_work.is_some() {
                                info!(?role, "depot role");
                                l.role = Some(role);
                            }
                        }
                    }
                    if l.mind.is_some() {
                        let t = now.zip(clock);
                        if self.mind_tick(l, &sender, activity, t, role) {
                            info!("off shift and home; leaving the game");
                            return End::Off;
                        }
                        self.say_for_rules(l, &sender).await;
                    } else {
                        self.think(l, &sender, allowed, role);
                    }
                }
                _ = state_tick.tick() => {
                    let action = life.as_ref().map(|l| match (&l.task, &l.slot) {
                        (Some((_, label, _)), _) => label.clone(),
                        _ if l.shelter.is_some() => "shelter".to_string(),
                        (None, Some(r)) => r.name.to_string(),
                        (None, None) => "idle".to_string(),
                    });
                    let status = life
                        .as_ref()
                        .and_then(|l| serde_json::to_value(l.state.status()).ok())
                        .and_then(|v| v.as_str().map(str::to_string));
                    let _ = link.tx.try_send(ClientMessage::State {
                        action,
                        muted: moderation.is_silenced(),
                        last_say: None,
                        model_latency_ms: None,
                        status,
                    });
                }
                _ = know_tick.tick() => {
                    let Some(l) = life.as_ref() else { continue };
                    // Let the session settle first; the next round reads it.
                    if l.since.elapsed() < SETTLE {
                        continue;
                    }
                    let (desk, state) = (Arc::clone(&desk), Arc::clone(&l.state));
                    tokio::spawn(
                        async move {
                            let k = crate::mind::knowledge::learn(&desk).await;
                            debug!(
                                corporations = k.corporations.len(),
                                friends = k.friends.len(),
                                requests = k.requests.len(),
                                wallet = ?k.wallet,
                                goods = k.goods.len(),
                                "what it knows of itself"
                            );
                            crate::mind::knowledge::store(&state, &k);
                            // Friendships offered: accepted as its character goes.
                            let sociable = crate::dialogue::dialogue_facts(&state).get("trait.sociable").copied().unwrap_or(0.5);
                            if sociable < ACCEPTS_FRIENDS_FROM {
                                return;
                            }
                            for r in &k.requests {
                                match crate::mind::knowledge::befriend(&desk, &state, &r.from).await {
                                    Ok(()) => info!(friend = %r.name, "friend request accepted"),
                                    Err(e) => debug!(error = %e, "friend request not accepted"),
                                }
                            }
                        }
                        .in_current_span(),
                    );
                }
                _ = stats_tick.tick() => {
                    let total = link.stats.bytes_in.load(Ordering::Relaxed);
                    info!(
                        bytes_per_s = (total - bytes) / STATS_EVERY.as_secs(),
                        datagrams = link.stats.datagrams_in.load(Ordering::Relaxed),
                        refused = refused_count,
                        not_sent = blocked,
                        act_rtt_ms = ?rtt.median_ms(),
                        "gateway link"
                    );
                    bytes = total;
                }
            }
        }
    }

    fn begin(
        &self,
        player_id: &str,
        vehicles: bool,
        fields: Option<&RoleFields>,
        kept: Option<&HashMap<String, f64>>,
    ) -> crate::error::Result<Life> {
        let (spec, pending) = match &self.source {
            Source::Defined(d) => (d.to_spec(player_id, vehicles)?, d.named_spots()),
            // Without a role yet, nothing to do until it has one.
            Source::Assigned => match fields {
                Some(f) => (f.to_spec(player_id, &self.name)?, Vec::new()),
                None => (empty_spec(player_id), Vec::new()),
            },
        };
        let mut spec = spec;
        if let (Source::Defined(d), Some(llm)) = (&self.source, spec.llm.as_mut()) {
            portrait::tell(llm, &self.portraits(d.post.as_ref(), &self.name));
            if let Some((village, me)) = place_of(d) {
                self.tell_who(llm, village, me);
            }
            if !d.ties.is_empty() {
                llm.persona.get_or_insert_with(String::new).push_str(&ties::told_written(&d.ties));
                let roster = self.shared.board.roster.lock().unwrap();
                llm.close = ties::close_written(&d.ties, |who| Some(roster.0.iter().find(|n| n.name == who)?.id));
            }
        }
        self.shared.models.apply(player_id, &self.name, spec.llm.as_mut());
        if let (Some(p), Some(told)) = (spec.llm.as_mut().and_then(|l| l.persona.as_mut()), looks::told(&self.name)) {
            p.push(' ');
            p.push_str(told);
        }
        let mind = self.mind_for(fields);
        self.give_dialogues(&mut spec, mind.as_ref().map(|(m, _)| m.as_ref()));
        let mut l = Life {
            id: player_id.parse().ok(),
            me: player_id.to_string(),
            vehicles,
            world: Arc::new(WorldView::new(player_id.into())),
            state: Arc::new(NpcState::new()),
            registry: Arc::new(ActionRegistry::from_spec(&spec, self.llm.as_ref())),
            spec,
            mirror: Mirror::default(),
            since: Instant::now(),
            pending,
            slot: None,
            chat: None,
            unassigned: matches!(self.source, Source::Assigned) && fields.is_none(),
            role: None,
            last_action: None,
            mind: mind.map(|(m, r)| MindLife::new(m, r, kept, player_id, self.traits())),
            task: None,
            lent: None,
            saved_llm: None,
            saved_talks: None,
            placed: None,
            place_asked: None,
            names_of: None,
            look: self.look_for(player_id),
            dressed: 0,
            alarm: None,
            alarm_read: Instant::now(),
            village: None,
            warned: false,
            shelter: None,
        };
        if matches!(self.source, Source::Assigned) {
            self.settle_in(&mut l);
        }
        Ok(l)
    }

    /// A role given while in game: the actions are rebuilt on it.
    fn take_role(&self, l: &mut Life, f: &RoleFields) {
        match f.to_spec(&l.me, &self.name) {
            Ok(mut spec) => {
                let mind = self.mind_for(Some(f));
                self.give_dialogues(&mut spec, mind.as_ref().map(|(m, _)| m.as_ref()));
                l.registry = Arc::new(ActionRegistry::from_spec(&spec, self.llm.as_ref()));
                l.spec = spec;
                self.settle_in(l);
                l.halt();
                l.mind = mind.map(|(m, r)| MindLife::new(m, r, None, &l.me, self.traits()));
            }
            Err(e) => warn!(error = %e, "the role's spec is invalid"),
        }
    }

    /// An NPC that works spawns in its habitation, and `going_to_work` walks it
    /// out from there (as the service's runtime); its depot knows it.
    fn settle_in(&self, l: &mut Life) {
        if l.spec.place_where_work.is_some() && l.slot.is_none() {
            l.state.set_status(NpcStatus::AtHome);
        }
        self.shared.workforce.insert_spec(&l.spec);
    }

    /// The traits its definition sets.
    /// The look to give it, if the game's own does not do.
    fn look_for(&self, player_id: &str) -> Option<String> {
        let (role, own) = match &self.source {
            Source::Defined(d) => (Some(d.name.as_str()), d.appearance.as_deref()),
            Source::Assigned => (None, None),
        };
        looks::look_of(player_id.parse().ok()?, &self.name, role, own)
    }

    fn traits(&self) -> &std::collections::BTreeMap<String, f64> {
        static NONE: std::sync::OnceLock<std::collections::BTreeMap<String, f64>> = std::sync::OnceLock::new();
        match &self.source {
            Source::Defined(d) => &d.traits,
            Source::Assigned => NONE.get_or_init(Default::default),
        }
    }

    /// What the narration wrote of whoever holds `post` under this name.
    fn portraits(&self, post: Option<&portrait::Post>, name: &str) -> Vec<Arc<portrait::Portrait>> {
        portrait::of(self.shared.board.portraits.read().unwrap().values(), post, name)
    }

    /// Who is who in its village, for the model.
    fn tell_who(&self, cfg: &mut LlmConfig, village: &str, me: who::Me) {
        if let Some(v) = self.shared.board.who.read().unwrap().get(village) {
            cfg.persona.get_or_insert_with(String::new).push_str(&v.told(me));
        }
    }

    /// The same, answered with no model.
    fn who_answers(&self, village: &str, me: who::Me) -> Vec<crate::dialogue::Dialogue> {
        self.shared.board.who.read().unwrap().get(village).map(|v| v.answers(me)).unwrap_or_default()
    }

    /// Its dialogue trees: its definition's and its mind's, and first the subjects it dodges.
    fn give_dialogues(&self, spec: &mut NpcSpec, mind: Option<&Mind>) {
        let (own, dodges, arc, post) = match &self.source {
            Source::Defined(d) => (d.dialogues.as_slice(), &d.dodges[..], &d.arc[..], d.post.as_ref()),
            Source::Assigned => (&[][..], &[][..], &[][..], None),
        };
        let ids = own.iter().chain(mind.map_or(&[][..], |m| m.dialogues.as_slice()));
        let all = self.shared.dialogues.read().unwrap();
        let written = ids.filter_map(|id| all.get(id)).map(|d| d.as_ref().clone());
        let place = match &self.source {
            Source::Defined(d) => place_of(d),
            Source::Assigned => None,
        };
        let mut known = place.map(|(village, me)| self.who_answers(village, me)).unwrap_or_default();
        if let Source::Defined(d) = &self.source {
            known.extend(ties::answers_written(&d.ties));
            known.extend(d.citizen.as_ref().map(ties::answers_of).unwrap_or_default());
        }
        let list = portrait::dodging(dodges, "own").into_iter().chain(written).chain(known).collect();
        let talks = portrait::talks(&self.portraits(post, &self.name), list, (dodges, arc), |id| all.get(id).cloned());
        drop(all);
        spec.dialogues = Arc::new(std::sync::Mutex::new(talks));
        // The studio updates them while it plays (`client::content::apply`).
        if let Ok(id) = spec.uuid.parse() {
            self.shared.board.talks.lock().unwrap().insert(id, Arc::clone(&spec.dialogues));
        }
    }

    /// What a character of the village is besides, when it is this citizen for good (`settlers::definition_of`).
    fn standing(&self, lent: &Lent) -> String {
        match &self.source {
            Source::Defined(d) if d.character && d.citizen.as_ref().is_some_and(|c| c.citizen == lent.citizen) => {
                citizen::standing_of(lent)
            }
            _ => String::new(),
        }
    }

    /// Its mind, and its role's name: the definition's `mind:`, else its role's.
    fn mind_for(&self, fields: Option<&RoleFields>) -> Option<(Arc<Mind>, Option<String>)> {
        match &self.source {
            Source::Defined(d) => {
                let name = d.mind.as_ref()?;
                let m = self.shared.minds.read().unwrap().get(name).cloned();
                if m.is_none() {
                    warn!(mind = %name, "no such mind; played on its action profile");
                }
                Some((m?, None))
            }
            Source::Assigned => {
                let role = fields?.role;
                let m = self.shared.minds.read().unwrap().get(role).cloned()?;
                Some((m, Some(role.to_string())))
            }
        }
    }

    /// The mind weighs its goals and runs its plan, one step at a time.
    /// `true`: off its hours and home, it leaves the game.
    fn mind_tick(
        &self,
        l: &mut Life,
        sender: &HorizonSender,
        activity: Option<Activity>,
        time: Option<(crate::clock::PlanetTime, Clock)>,
        role: DepotRole,
    ) -> bool {
        remember_home(&l.world, &l.state);
        if l.since.elapsed() < SETTLE || l.world.my_position().is_none() {
            return false;
        }
        let m = l.mind.as_mut().expect("a mind");
        if m.step.as_ref().is_some_and(|s| s.1.is_finished()) {
            let (step, h) = m.step.take().expect("checked");
            let (ok, partner) = futures_util::FutureExt::now_or_never(h).and_then(|r| r.ok()).unwrap_or((false, None));
            m.partner = partner;
            info!(goal = ?m.agent.goal(), step = %step.label, ok, "step over");
            if let Some(goal) = m.agent.done(&step, ok, Instant::now()) {
                m.urges.spend(&goal);
                // A promise behind it is kept, and remembered.
                if let Some(p) = crate::mind::promise::keep(&l.state, &goal) {
                    info!(%goal, to = ?p.to_name, "promise kept");
                    self.remember_kept(&p, &goal);
                    crate::mind::affinity::add(&l.state, &p.to, crate::mind::affinity::PROMISE_KEPT);
                }
            }
        }
        if m.last.elapsed() < MIND_EVERY {
            return false;
        }
        if m.saved.elapsed() >= NEEDS_EVERY {
            m.saved = Instant::now();
            self.keep_mind(
                m.agent.snapshot(),
                crate::mind::promise::pending(&l.state),
                crate::mind::affinity::all(&l.state),
            );
        }
        let hours = m.last.elapsed().as_secs_f64() * time.map_or(1.0, |(_, c)| c.rate()) / 3600.0;
        m.last = Instant::now();
        let mut senses = crate::mind::exec::senses(&m.places, &l.spec, &l.world, &l.state, &self.shared.social);
        if let Some(a) = activity {
            senses.insert(format!("shift.{}", a.key()), 1.0);
        }
        if let Some(r) = &m.role {
            senses.insert(format!("role.{r}"), 1.0);
        }
        if let Some((t, c)) = time {
            senses.insert("hour".into(), t.hour_f / c.rotation_h());
        }
        // Its rules look at what happened; their urges and facts count at once.
        if !m.agent.mind.rules.is_empty() {
            let events = rule_events(&l.world, &mut m.heard_at);
            let facts = m.agent.inputs(&senses);
            let now = Instant::now();
            for f in m.watch.look(&m.agent.mind.rules, &facts, &events, now) {
                info!(rule = %f.rule, who = ?f.who, "rule");
                for e in f.then {
                    match e {
                        crate::mind::rules::Effect::Set(facts) => {
                            for (k, v) in facts {
                                l.state.set(format!("fact:{k}"), json!(v));
                                senses.insert(k, v);
                            }
                        }
                        crate::mind::rules::Effect::Want { goal, strength, duration } => {
                            m.urges.give(&goal, strength, duration, now)
                        }
                        other => m.to_say.push((f.who.clone(), other)),
                    }
                }
            }
        }
        m.urges.into_inputs(&mut senses, Instant::now());
        // Off its hours and home, with nothing under way: out of the game.
        if activity == Some(Activity::Off) && senses.get("at.home") == Some(&1.0) && m.step.is_none() {
            self.keep_mind(
                m.agent.snapshot(),
                crate::mind::promise::pending(&l.state),
                crate::mind::affinity::all(&l.state),
            );
            return true;
        }
        let before = m.agent.goal().map(str::to_string);
        let next = m.agent.tick(&senses, hours, m.step.is_some(), Instant::now());
        // What its model is told of it (`mind::promise`).
        let mind = &m.agent.mind;
        let goal = m.agent.goal().map(str::to_string);
        let summary = crate::mind::promise::Summary {
            doing: goal.as_deref().and_then(|g| mind.goals.iter().find(|x| x.name == g)).and_then(|g| g.about.clone()),
            goal,
            feel: m.agent.feelings(),
            personality: m.agent.mind.personality(&m.agent.traits),
            shift: activity.map(|a| a.key().to_string()),
            offers: mind
                .goals
                .iter()
                .filter(|g| g.promise)
                .map(|g| crate::mind::promise::Offer {
                    goal: g.name.clone(),
                    about: g.about.clone().unwrap_or_default(),
                })
                .collect(),
        };
        crate::mind::promise::set_summary(&l.state, &summary);
        // Its inputs, for the conditions of its dialogues.
        if let Ok(v) = serde_json::to_value(m.agent.inputs(&senses)) {
            l.state.set(crate::mind::promise::INPUTS_KEY, v);
        }
        if m.agent.goal() != before.as_deref() {
            // `why`: what weighed on the choice, for the studio to say in words.
            let why = m.agent.why(&senses).and_then(|w| serde_json::to_string(&w).ok());
            info!(goal = ?m.agent.goal(), why = why.as_deref().unwrap_or(""), "goal");
        }
        match next {
            Next::Wait => {}
            Next::Run(p) => self.start_step(l, sender, p, role),
            Next::Switch(p) => {
                l.halt();
                if let Some(p) = p {
                    self.start_step(l, sender, p, role);
                }
            }
        }
        // Still answers aloud while it goes about its plan.
        if l.mind.as_ref().is_some_and(|m| m.step.is_some()) {
            self.chat_aside(l, sender, None);
        }
        false
    }

    /// A kept promise is something to remember, for its next conversations.
    fn remember_kept(&self, p: &crate::mind::promise::Promise, goal: &str) {
        let (store, npc, p, goal) = (Arc::clone(&self.shared.store), self.npc, p.clone(), goal.to_string());
        tokio::spawn(async move {
            use crate::llm::MemoryStore;
            let note = crate::llm::MemoryNote { text: format!("Tu as tenu ta promesse ({goal})."), importance: 3 };
            if let Err(e) = store.remember(npc, Some((&p.to, p.to_name.as_deref())), &note).await {
                warn!(error = %e, "cannot remember a kept promise");
            }
        });
    }

    /// Its needs and promises, kept in the client's store.
    fn keep_mind(
        &self,
        needs: HashMap<String, f64>,
        promises: Vec<crate::mind::promise::Promise>,
        affinity: HashMap<String, crate::mind::affinity::Entry>,
    ) {
        let (store, npc) = (Arc::clone(&self.shared.store), self.npc);
        tokio::spawn(async move {
            if let Err(e) = store.save_needs(npc, &needs).await {
                warn!(error = %e, "cannot keep the NPC's needs");
            }
            if let Err(e) = store.save_promises(npc, &promises).await {
                warn!(error = %e, "cannot keep the NPC's promises");
            }
            if let Err(e) = store.save_affinity(npc, &affinity).await {
                warn!(error = %e, "cannot keep the NPC's feelings");
            }
        });
    }

    fn start_step(&self, l: &mut Life, sender: &HorizonSender, p: Planned, role: DepotRole) {
        let mut ctx = self.context(l, sender, None, role);
        let spec = l.spec.clone();
        let m = l.mind.as_mut().expect("a mind");
        let (prim, mut partner, social) = (p.primitive.clone(), m.partner.clone(), Arc::clone(&self.shared.social));
        debug!(step = %p.label, "step");
        let h = tokio::spawn(
            async move {
                match crate::mind::exec::run(&prim, &mut ctx, &spec, &mut partner, &social).await {
                    Ok(ok) => (ok, partner),
                    Err(e) => {
                        warn!(error = %e, "step failed");
                        (false, partner)
                    }
                }
            }
            .in_current_span(),
        );
        m.step = Some((p, h));
    }

    fn context(
        &self,
        l: &Life,
        sender: &HorizonSender,
        allowed: Option<HashSet<String>>,
        role: DepotRole,
    ) -> ActionContext {
        ActionContext {
            // Lent, it answers under the citizen's name.
            npc_name: l.lent.as_ref().map_or_else(|| self.name.clone(), |c| citizen::citizen(c).name),
            world: Arc::clone(&l.world),
            state: Arc::clone(&l.state),
            send: sender.clone(),
            rng: StdRng::from_entropy(),
            allowed_actions: allowed,
            depot_role: role,
            npc_id: l.id,
        }
    }

    /// Play its manual task, if it has one: true while the task holds it (or
    /// waits for the NPC to settle), so its own life waits.
    async fn manual_task(&self, l: &mut Life, sender: &HorizonSender) -> bool {
        let board = &self.shared.board;
        if let Some((id, _, h)) = &l.task {
            if h.is_finished() {
                l.task = None;
            } else if board.cancelled.lock().unwrap().remove(id) {
                info!(task = id, "manual task cancelled");
                l.halt();
                l.state.set_status(NpcStatus::Idle);
            } else {
                self.chat_aside(l, sender, None);
                return true;
            }
        }
        if !board.tasks.lock().unwrap().contains(&self.npc) {
            return false;
        }
        // Not before it knows where it stands.
        if l.since.elapsed() < SETTLE || l.world.my_position().is_none() {
            return true;
        }
        let task = match self.shared.store.next_task(self.npc).await {
            Ok(Some(t)) => t,
            Ok(None) => {
                board.tasks.lock().unwrap().remove(&self.npc);
                return false;
            }
            Err(e) => {
                warn!(error = %e, "cannot read its tasks");
                return false;
            }
        };
        match self.shared.store.start_task(task.id).await {
            Ok(true) => {}
            // Cancelled meanwhile: the next one, at the next tick.
            Ok(false) => return true,
            Err(e) => {
                warn!(error = %e, "cannot start its task");
                return false;
            }
        }
        // What it was doing stops; its mind plans again after.
        l.halt();
        let ctx = self.context(l, sender, None, DepotRole::Uncoordinated);
        let label = super::tasks::label(&task);
        let (id, spec, store) = (task.id, l.spec.clone(), Arc::clone(&self.shared.store));
        let h = tokio::spawn(super::tasks::execute(task, ctx, spec, store).in_current_span());
        l.task = Some((id, label, h));
        true
    }

    /// While something else holds the NPC, it still answers aloud.
    fn chat_aside(&self, l: &mut Life, sender: &HorizonSender, allowed: Option<HashSet<String>>) {
        if l.chat.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        let mut ctx = self.context(l, sender, allowed, DepotRole::Uncoordinated);
        if let Some(a) = l.registry.chat_candidate(&ctx) {
            l.chat = Some(tokio::spawn(
                async move {
                    if let Err(e) = a.run_chat(&mut ctx).await {
                        warn!(error = %e, "spoken answer failed");
                    }
                }
                .in_current_span(),
            ));
        }
    }

    /// Keep the NPC's identity in step with the game's `lent` property: while the game server lends its body to a citizen
    /// of the background crowd it is that citizen (name, temper, job: [`citizen::citizen`]) and does nothing but talk;
    /// handed back, it is itself again. True while lent.
    fn lent_tick(&self, l: &mut Life) -> bool {
        let wanted = l.world.my_property("lent").and_then(|v| Lent::from_value(&v));
        if wanted == l.lent {
            return wanted.is_some();
        }
        l.halt();
        l.state.set_status(NpcStatus::Idle);
        for led in [FOLLOW_TARGET_KEY, INSIST_KEY] {
            l.state.remove(led);
        }
        match &wanted {
            Some(lent) => {
                let who = citizen::citizen(lent);
                info!(citizen = lent.citizen, village = %lent.village, name = %who.name, "lent to a citizen");
                if l.lent.is_none() {
                    l.saved_llm = Some(l.spec.llm.clone());
                }
                let mut cfg = l.saved_llm.clone().flatten().unwrap_or_default();
                cfg.enabled = true;
                who::Village::learn(&mut self.shared.board.who.write().unwrap(), lent);
                cfg.persona = Some(who.persona + &self.standing(lent));
                let post = lent.head.as_ref().map(citizen::Head::post);
                let portraits = self.portraits(post.as_ref(), &who.name);
                portrait::tell(&mut cfg, &portraits);
                let me = who::Me::Citizen(lent.citizen);
                self.tell_who(&mut cfg, &lent.village, me);
                let mut known = self.who_answers(&lent.village, me);
                known.extend(ties::answers_of(lent));
                known.extend(lent.around.answers(lent.citizen));
                if let Some(own) = l.saved_talks.take() {
                    *l.spec.dialogues.lock().unwrap() = own;
                }
                if !portraits.is_empty() || !known.is_empty() {
                    // The body's own talk goes on under the citizen's, but a notable has theirs.
                    let mut own =
                        if portraits.is_empty() { l.spec.dialogues.lock().unwrap().list.clone() } else { Vec::new() };
                    own.retain(|d| !d.id.starts_with("who_"));
                    own.extend(known);
                    let all = self.shared.dialogues.read().unwrap();
                    let theirs = portrait::talks(&portraits, own, (&[], &[]), |id| all.get(id).cloned());
                    l.saved_talks = Some(std::mem::replace(&mut *l.spec.dialogues.lock().unwrap(), theirs));
                }
                cfg.knowledge = citizen::knowledge_of(lent);
                cfg.close = ties::close_to(lent);
                // The notes are the citizen's, not the body's: they know who came back, the next one it stands for does not.
                cfg.remembers_as = Some(citizen::citizen_id(lent));
                cfg.workplace = lent.workplace.clone();
                cfg.lets_speak_first = citizen::is_parleur(&self.name);
                let remember = crate::llm::ToolKind::Remember.name();
                if !cfg.tools.iter().any(|t| t == remember) {
                    cfg.tools.push(remember.into());
                }
                let (store, met) = (Arc::clone(&self.shared.store), lent.clone());
                tokio::spawn(async move {
                    if let Err(e) = store.meet_citizen(&met).await {
                        warn!(error = %e, "a citizen met is not kept");
                    }
                });
                l.spec.llm = Some(cfg);
            }
            None => {
                info!("handed back");
                if let Some(saved) = l.saved_llm.take() {
                    l.spec.llm = saved;
                }
                if let Some(own) = l.saved_talks.take() {
                    *l.spec.dialogues.lock().unwrap() = own;
                }
            }
        }
        l.lent = wanted;
        l.registry = Arc::new(ActionRegistry::from_spec(&l.spec, self.llm.as_ref()));
        l.lent.is_some()
    }

    /// Nobody wears their name: it knows the players who gave it theirs, in this session or another. A body lent to
    /// another citizen forgets them, that citizen has their own.
    async fn know_names(&self, l: &mut Life) {
        let whose = l.spec.llm.as_ref().and_then(|c| c.remembers_as).or(l.id);
        let Some(me) = whose else { return };
        if l.names_of != whose {
            match self.shared.store.acquainted(me).await {
                Ok(known) => l.world.know_only(known),
                Err(e) => {
                    warn!(error = %e, "cannot read whom it knows");
                    l.world.know_only(HashSet::new());
                }
            }
            l.names_of = whose;
        }
        for player in l.world.meet() {
            info!(%player, "somebody gave it their name");
            if let Err(e) = self.shared.store.meet(me, &player).await {
                warn!(error = %e, "a name learnt is not kept");
            }
        }
    }

    /// Its story with each player around (`dialogue::story`): read when they come, kept as it goes, forgotten from
    /// memory when they leave. A secret told is known to be known by whoever else is with that player.
    async fn know_stories(&self, l: &mut Life) {
        let Some(me) = l.spec.llm.as_ref().and_then(|c| c.remembers_as).or(l.id) else { return };
        let here: Vec<String> = l.world.players.iter().filter(|p| !p.is_npc).map(|p| p.uuid.clone()).collect();
        let world = self.shared.board.world.read().unwrap().clone();
        let (learnt, new) = {
            let mut d = l.spec.dialogues.lock().unwrap();
            let learnt = d.story.take_learnt();
            d.story.plays(Some(me));
            d.story.world = world;
            d.story.news = l.village.as_deref().map(|v| self.shared.board.journal.news(v)).unwrap_or_default();
            d.story.keep_only(|p| here.iter().any(|h| h == p));
            for p in &here {
                d.story.note(p, story::TRUST, crate::mind::affinity::of(&l.state, p) as f64);
            }
            (learnt, here.into_iter().filter(|p| !d.story.knows_of(p)).collect::<Vec<_>>())
        };
        for (whose, player, fact, v) in learnt {
            if let Err(e) = self.shared.store.keep_story(whose.unwrap_or(me), &player, &fact, v).await {
                warn!(error = %e, "a step of its story is not kept");
            }
            if fact.starts_with(story::KNOWS) {
                info!(%player, %fact, "a secret is told");
                for talks in self.shared.board.talks.lock().unwrap().values() {
                    talks.lock().unwrap().story.note(&player, &fact, v);
                }
            }
        }
        for player in new {
            match self.shared.store.story(me, &player).await {
                Ok(kept) => l.spec.dialogues.lock().unwrap().story.restore(&player, kept),
                Err(e) => warn!(error = %e, "cannot read its story with a player"),
            }
        }
    }

    /// The citizen of the crowd it is for good (`client::settlers`).
    fn settler(&self) -> Option<&Lent> {
        match &self.source {
            Source::Defined(d) => d.citizen.as_ref(),
            Source::Assigned => None,
        }
    }

    /// Ask the game for the citizen's place until it is given (`lent`). True while it waits.
    async fn wait_for_place(&self, l: &mut Life, sender: &HorizonSender, c: &Lent, given: bool) -> bool {
        {
            let mut watched = self.shared.board.watched.lock().unwrap();
            if given && player_within(&l.world, WATCHED_M) {
                watched.insert(self.npc);
            } else {
                watched.remove(&self.npc);
            }
        }
        if given {
            let since = *l.placed.get_or_insert_with(Instant::now);
            return since.elapsed() < STAND_FOR;
        }
        l.placed = None;
        if l.since.elapsed() > SETTLE && l.place_asked.is_none_or(|t| t.elapsed() > ASK_PLACE_EVERY) {
            l.place_asked = Some(Instant::now());
            let act = Act::CrowdSettle { village: c.village.clone(), citizen: c.citizen };
            if let Err(e) = sender.act(&act, &l.me).await {
                debug!(error = %e, "the citizen's place is not asked for");
            }
        }
        true
    }

    /// Read the village's alarm, and keep it among the NPC's facts.
    fn hear_alarm(&self, l: &mut Life) {
        if l.alarm_read.elapsed() < ALARM_EVERY {
            return;
        }
        l.alarm_read = Instant::now();
        let (village, heard) = alarm::village_here(&l.world).unzip();
        let heard = heard.flatten();
        if let (Some(v), Some(Alarm::During)) = (&village, heard) {
            if l.alarm.map(|(a, _)| a) != heard {
                let now = crate::clock::unix_s() as i64;
                let shared = Arc::clone(&self.shared);
                let storm = journal::Entry::storm(v, now);
                tokio::spawn(async move { shared.happened(storm, now).await });
            }
        }
        l.village = village;
        if heard == l.alarm.map(|(a, _)| a) {
            return;
        }
        info!(alarm = ?heard, "storm alarm");
        alarm::note(&l.state, heard);
        if heard.is_some() {
            l.state.remove(FOLLOW_TARGET_KEY); // everyone for themselves
        }
        l.alarm = heard.map(|a| (a, l.alarm.map_or_else(Instant::now, |(_, since)| since)));
        l.warned &= heard.is_some();
    }

    /// Tell the player it talks with, once by alarm. True if it did.
    async fn warn_of_storm(&self, l: &mut Life, sender: &HorizonSender) -> bool {
        let Some((alarm, _)) = l.alarm.filter(|_| !l.warned && l.state.in_conversation()) else { return false };
        let Some(to) = nearest_player(&l.world) else { return false };
        l.warned = true;
        let lang = l.world.players.get(&to).and_then(|p| p.conversation_lang.clone());
        let text = shelter::warning(alarm, lang.as_deref());
        sender
            .send("player", "client_action", json!({ "action": "dialog", "to": to, "text": text, "uuid": l.me }))
            .await
            .is_ok()
    }

    /// Shelter from the storm (`client::shelter`): true while that holds the NPC, so its own life waits.
    async fn shelter_tick(&self, l: &mut Life, sender: &HorizonSender) -> bool {
        let now = Instant::now();
        if l.shelter.is_none() {
            let Some((_, since)) = l.alarm else { return false };
            if l.since.elapsed() < SETTLE || l.world.my_position().is_none() {
                return false;
            }
            remember_home(&l.world, &l.state);
            if !shelter::free_to_go(&l.world, &l.state, since, now)
                || shelter::refuges(&l.spec, &l.world, &l.state).is_empty()
            {
                return false;
            }
            // What it was doing stops; its mind chooses afresh after.
            l.halt();
            if let Some(m) = l.mind.as_mut() {
                m.agent.interrupt();
                if let Some(s) = crate::mind::promise::summary(&l.state) {
                    let doing = Some(shelter::DOING.to_string());
                    let s = crate::mind::promise::Summary { goal: None, doing, ..s };
                    crate::mind::promise::set_summary(&l.state, &s);
                }
            }
            let warned = self.warn_of_storm(l, sender).await;
            info!(warned, "taking shelter");
            l.shelter = Some(Shelter::new(warned, now));
        }
        let refuges = shelter::refuges(&l.spec, &l.world, &l.state);
        let alarm = l.alarm.map(|(a, _)| a);
        let Some(s) = l.shelter.as_mut() else { return false };
        match s.step(&l.me, alarm, &refuges, now) {
            shelter::Step::Hold => {}
            shelter::Step::Walk(to, from_m) => {
                let mut ctx = self.context(l, sender, None, DepotRole::Uncoordinated);
                let (frame, at) = to.clone();
                let walk = tokio::spawn(
                    async move {
                        crate::mind::exec::walk(&mut ctx, &frame, at).await.unwrap_or_else(|e| {
                            warn!(error = %e, "cannot walk to shelter");
                            false
                        })
                    }
                    .in_current_span(),
                );
                if let Some(s) = l.shelter.as_mut() {
                    s.going(walk, to, from_m);
                }
            }
            shelter::Step::Over => {
                info!("the storm is over; out of shelter");
                l.halt();
                l.state.set_status(NpcStatus::Idle);
                return false;
            }
        }
        l.state.set_status(NpcStatus::Sheltering);
        // Still answers aloud; a parleur nobody borrows has nothing to say.
        if !citizen::is_parleur(&self.name) {
            self.chat_aside(l, sender, None);
        }
        true
    }

    fn think(&self, l: &mut Life, sender: &HorizonSender, allowed: Option<HashSet<String>>, role: DepotRole) {
        remember_home(&l.world, &l.state);
        if l.slot.as_ref().is_some_and(|r| r.handle.is_finished()) {
            l.slot = None;
        }
        if l.since.elapsed() < SETTLE || l.world.my_position().is_none() {
            return;
        }
        if l.slot.is_none() && !l.pending.is_empty() {
            self.find_places(l);
        }
        if let Some(r) = &l.slot {
            // Still answers aloud while something else holds the slot.
            if r.name != "llm_turn" {
                self.chat_aside(l, sender, allowed);
            }
            return;
        }
        let mut ctx = self.context(l, sender, allowed, role);
        let Some(action) = l.registry.pick(&ctx) else { return };
        let name = action.name();
        if l.last_action != Some(name) {
            l.last_action = Some(name);
            debug!(action = name, "action started");
        }
        l.registry.mark_started(name);
        let timeout = l.registry.timing_of(name).and_then(|t| t.timeout);
        let reg = Arc::clone(&l.registry);
        let handle = tokio::spawn(
            async move {
                match time::timeout(timeout.unwrap_or(Duration::MAX), action.run(&mut ctx)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => warn!(action = name, error = %e, "action failed"),
                    Err(_) => warn!(action = name, "action timed out"),
                }
                reg.mark_finished(name);
            }
            .in_current_span(),
        );
        l.slot = Some(Running { handle, name });
    }

    /// Look for the named places among what the NPC sees; the actions are
    /// rebuilt on the ones found, as the service does on a new spec.
    fn find_places(&self, l: &mut Life) {
        let Some(wd) = crate::world_data::WorldData::shared() else { return };
        let mut found = false;
        l.pending.retain(|(field, name)| {
            let Some(p) = crate::llm::geography::place_named(&l.world, &wd, name) else { return true };
            info!(place = %field, %name, at = %p.desc, "place found");
            let spot = Some(PlaceWhereWork { uuid: p.frame, planet: None, position: p.position });
            match *field {
                "home" => l.spec.home = spot,
                _ => l.spec.place_where_work = spot,
            }
            found = true;
            false
        });
        if found {
            l.registry = Arc::new(ActionRegistry::from_spec(&l.spec, self.llm.as_ref()));
        }
    }

    async fn answer(&self, query_id: String, kind: QueryKind, page: Option<String>) -> ClientMessage {
        let store = &self.shared.store;
        let (data, next_page) = match kind {
            QueryKind::MemoryList { filter } => match store.list(self.npc, filter.as_deref(), page.as_deref()).await {
                Ok((notes, next)) => (json!(notes), next),
                Err(e) => (json!({ "error": e.to_string() }), None),
            },
            QueryKind::MemoryGet { memory_id } => (json!(store.get(self.npc, &memory_id).await.ok().flatten()), None),
        };
        ClientMessage::QueryResult { query_id, data, next_page }
    }

    /// A game master's scenario: a dialogue for this session, and/or one opened
    /// for a player, whose first line the NPC says.
    async fn stage(&self, o: &Order, life: Option<&mut Life>, sender: &HorizonSender) -> AckResult {
        let OrderKind::Dialogue { yaml, open, player } = &o.kind else { return AckResult::Refused };
        info!(moderator = %o.moderator, open = ?open, "game master's scenario");
        if o.expires_at.is_some_and(|t| now_s() > t) {
            return AckResult::Refused;
        }
        let Some(l) = life else { return AckResult::Refused };
        if let Some(y) = yaml {
            match crate::dialogue::Dialogue::parse(y) {
                Ok(d) => l.spec.dialogues.lock().unwrap().add(d),
                Err(e) => {
                    warn!(error = %e, "scenario refused");
                    return AckResult::Failed;
                }
            }
        }
        let (Some(id), Some(player)) = (open, player) else { return AckResult::Done };
        match open_dialogue(l, sender, player, id).await {
            Some(true) => AckResult::Done,
            _ => AckResult::Failed,
        }
    }

    /// What its rules have it say: a line, or a dialogue opened, to the person
    /// concerned, else the nearest player. Not while silenced.
    async fn say_for_rules(&self, l: &mut Life, sender: &HorizonSender) {
        let Some(m) = l.mind.as_mut() else { return };
        let pending = std::mem::take(&mut m.to_say);
        for (who, e) in pending {
            let Some(to) = who.or_else(|| nearest_player(&l.world)) else { continue };
            match e {
                crate::mind::rules::Effect::Say(text) => {
                    l.state.talk_for(Duration::from_secs(10));
                    let _ = sender
                        .send(
                            "player",
                            "client_action",
                            json!({ "action": "dialog", "to": to, "text": text, "uuid": l.me }),
                        )
                        .await;
                }
                crate::mind::rules::Effect::Dialogue(id) => {
                    let opened = open_dialogue(l, sender, &to, &id).await;
                    if opened.is_none() {
                        debug!(dialogue = %id, "a rule's dialogue did not open");
                    }
                }
                _ => {}
            }
        }
    }

    /// Silence, movement and sanctions are the gateway's own doing; only the
    /// memory lives here.
    async fn obey(&self, o: &Order) -> AckResult {
        info!(order = o.kind.name(), moderator = %o.moderator, reason = ?o.reason, "moderation order");
        if o.expires_at.is_some_and(|t| now_s() > t) {
            return AckResult::Refused;
        }
        match &o.kind {
            OrderKind::Forget { memory_id } => match self.shared.store.forget(self.npc, memory_id.as_deref()).await {
                Ok(n) if n > 0 || memory_id.is_none() => AckResult::Done,
                _ => AckResult::Failed,
            },
            _ => AckResult::Refused,
        }
    }
}

fn empty_spec(uuid: &str) -> NpcSpec {
    serde_json::from_value(json!({ "uuid": uuid })).expect("a spec with defaults")
}

/// Open dialogue `id` for `player`: the NPC says its first line. `None`: it
/// did not open; `Some(false)`: the line could not be sent.
async fn open_dialogue(l: &mut Life, sender: &HorizonSender, player: &str, id: &str) -> Option<bool> {
    let outcome = l.spec.dialogues.lock().unwrap().open(player, id, Instant::now());
    let crate::dialogue::Outcome::Reply { line, effects, .. } = outcome else { return None };
    for (fact, v) in effects {
        l.state.set(format!("fact:{fact}"), serde_json::to_value(v).unwrap_or_default());
    }
    let text = match line {
        crate::dialogue::Line::Exact(t) | crate::dialogue::Line::Brief { fallback: Some(t), .. } => t,
        // A brief alone: the tree is open, the NPC answers the player's next line.
        crate::dialogue::Line::Brief { fallback: None, .. } => return Some(true),
    };
    l.state.talk_for(Duration::from_secs(20));
    Some(
        sender
            .send("player", "client_action", json!({ "action": "dialog", "to": player, "text": text, "uuid": l.me }))
            .await
            .is_ok(),
    )
}

/// Who is near, and what the players near said since the last look.
const RULE_RANGE_M: f64 = 12.0;

fn rule_events(world: &WorldView, heard_at: &mut HashMap<String, Instant>) -> crate::mind::rules::Events {
    let mut ev = crate::mind::rules::Events::default();
    let Some(me) = world.my_global_position() else { return ev };
    for p in world.players.iter() {
        if p.uuid == world.my_uuid {
            continue;
        }
        let Some(at) = world.resolve_global(p.position, p.parent_id.as_deref()) else { continue };
        let d = ((at.x - me.x).powi(2) + (at.y - me.y).powi(2) + (at.z - me.z).powi(2)).sqrt();
        if d > RULE_RANGE_M {
            continue;
        }
        if p.is_npc {
            ev.npcs.push(p.uuid.clone());
            continue;
        }
        ev.players.push(p.uuid.clone());
        if let (Some(text), Some(at), true) = (&p.conversation, p.conversation_at, p.speaks_to(&world.my_uuid)) {
            // A line said before it looked (an old one, at its first look) is not news.
            if heard_at.get(&p.uuid).is_none_or(|t| *t < at) {
                heard_at.insert(p.uuid.clone(), at);
                if at.elapsed() < Duration::from_secs(15) {
                    ev.heard.push((p.uuid.clone(), text.clone()));
                }
            }
        }
    }
    ev
}

/// The nearest player in range, to speak to.
fn nearest_player(world: &WorldView) -> Option<String> {
    let me = world.my_global_position()?;
    world
        .players
        .iter()
        .filter(|p| !p.is_npc && p.uuid != world.my_uuid)
        .filter_map(|p| {
            let at = world.resolve_global(p.position, p.parent_id.as_deref())?;
            let d = ((at.x - me.x).powi(2) + (at.y - me.y).powi(2) + (at.z - me.z).powi(2)).sqrt();
            (d <= RULE_RANGE_M).then(|| (d, p.uuid.clone()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, u)| u)
}

/// The village it is known in, and who it is there.
fn place_of(d: &Definition) -> Option<(&str, who::Me)> {
    let citizen = d.citizen.as_ref().map(|c| (c.village.as_str(), who::Me::Citizen(c.citizen)));
    citizen.or_else(|| Some((d.post.as_ref()?.heads.as_deref()?, who::Me::Head)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{horizon::messages::Vec3, world::alarm::tests as world};

    async fn brain(id: Uuid) -> (Brain, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("npc-brain-{id}"));
        let shared = Shared {
            store: Arc::new(Store::open(&dir.join("client.sqlite")).await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        };
        let def = Definition::parse(
            "format_version: 1\nname: Zoé Vernier\naction_profile: [take_a_walk]\n\
             home: {uuid: '', position: {x: 100.0, y: 0.0, z: 0.0}}\n",
        )
        .unwrap();
        let source = Source::Defined(Box::new(def));
        (Brain { npc: id, name: "Zoé Vernier".into(), source, llm: None, shared: Arc::new(shared) }, dir)
    }

    /// The acts sent since the last look, by name.
    async fn sent(rx: &mut mpsc::Receiver<Value>) -> Vec<Value> {
        // The walk is a task of its own.
        time::sleep(Duration::from_millis(50)).await;
        std::iter::from_fn(|| rx.try_recv().ok()).map(|m| m["data"].clone()).collect()
    }

    fn act(sent: &[Value], name: &str) -> Option<Value> {
        sent.iter().find(|a| a["action"] == name).cloned()
    }

    /// Decided on 2026-12-26: the work of the warehouse stops for a storm too, the box in hands put down first.
    #[tokio::test]
    async fn the_siren_stops_a_warehouse_worker_once_its_box_is_down() {
        use crate::actions::depot_store_item::SHELF_BOX_IN_HANDS_KEY;
        let id = Uuid::new_v4();
        let (b, dir) = brain(id).await;
        let (tx, _rx) = mpsc::channel(64);
        let sender = HorizonSender::__test_new(tx);
        let mut l = b.begin("me", false, None, None).unwrap();
        l.world = Arc::new(world::standing());
        l.since = Instant::now() - SETTLE;
        l.slot = Some(Running { handle: tokio::spawn(std::future::pending()), name: "depot_store_item" });
        l.state.set(SHELF_BOX_IN_HANDS_KEY, json!("box"));
        world::village(&l.world, "village", 50.0, 1_000.0, "warning");
        l.alarm_read = Instant::now() - ALARM_EVERY;
        b.hear_alarm(&mut l);
        assert!(!b.shelter_tick(&mut l, &sender).await, "it puts its box down first");
        assert!(l.slot.is_some());

        l.state.remove(SHELF_BOX_IN_HANDS_KEY);
        assert!(b.shelter_tick(&mut l, &sender).await);
        assert!(l.slot.is_none(), "its work stops");
        assert_eq!(l.state.status(), NpcStatus::Sheltering);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn the_siren_interrupts_a_talk_sends_it_home_and_lets_it_out_after() {
        let id = Uuid::new_v4();
        let (b, dir) = brain(id).await;
        let (tx, mut rx) = mpsc::channel(64);
        let sender = HorizonSender::__test_new(tx);
        let mut l = b.begin("me", false, None, None).unwrap();
        l.world = Arc::new(world::standing());
        l.since = Instant::now() - SETTLE;
        let ring = |l: &mut Life, state: &str| {
            world::village(&l.world, "village", 50.0, 1_000.0, state);
            l.alarm_read = Instant::now() - ALARM_EVERY;
            b.hear_alarm(l);
        };
        ring(&mut l, "off");
        assert!(!b.shelter_tick(&mut l, &sender).await, "its own life");

        // It strolls and talks with a player when the siren sounds.
        let mut alice = crate::world::state::PlayerState::new("alice".into());
        alice.position = Vec3 { x: 2.0, y: 0.0, z: 0.0 };
        l.world.players.insert("alice".into(), alice);
        l.state.talk_for(Duration::from_secs(20));
        l.slot = Some(Running { handle: tokio::spawn(std::future::pending()), name: "take_a_walk" });
        ring(&mut l, "warning");
        assert!(b.shelter_tick(&mut l, &sender).await);
        assert!(l.slot.is_none(), "its stroll stops");
        let told = sent(&mut rx).await;
        assert_eq!(act(&told, "dialog").expect("it warns")["to"], "alice");
        assert!(act(&told, "npc_go_to_position").is_none(), "and lets it be heard");
        assert_eq!(l.state.status(), NpcStatus::Sheltering);

        l.shelter = Some(Shelter::new(false, Instant::now() - SETTLE));
        assert!(b.shelter_tick(&mut l, &sender).await);
        let way = act(&sent(&mut rx).await, "npc_go_to_position").expect("it goes home");
        assert_eq!(way["position"]["x"], 100.0);
        // A task given by hand wins, then the siren again, without a second warning.
        l.halt();
        assert!(l.shelter.is_none());
        assert!(b.shelter_tick(&mut l, &sender).await);
        assert!(act(&sent(&mut rx).await, "dialog").is_none());

        ring(&mut l, "off");
        assert!(b.shelter_tick(&mut l, &sender).await, "not out at once");
        let s = l.shelter.as_mut().unwrap();
        assert!(matches!(s.stage, shelter::Stage::ComingOut(_)));
        s.stage = shelter::Stage::ComingOut(Instant::now());
        assert!(!b.shelter_tick(&mut l, &sender).await, "its own life again");
        assert_eq!((l.state.status(), l.shelter.is_none(), l.warned), (NpcStatus::Idle, true, false));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_lent_body_warns_and_answers_under_the_citizen_s_name() {
        let id = Uuid::new_v4();
        let (b, dir) = brain(id).await;
        let (tx, _rx) = mpsc::channel(64);
        let sender = HorizonSender::__test_new(tx);
        let mut l = b.begin("me", false, None, None).unwrap();
        assert_eq!(b.context(&l, &sender, None, DepotRole::Uncoordinated).npc_name, "Zoé Vernier");
        l.lent = Lent::from_value(&json!({ "c": 3, "v": "village", "s": 7, "g": "f" }));
        let who = citizen::citizen(l.lent.as_ref().unwrap());
        assert_eq!(b.context(&l, &sender, None, DepotRole::Uncoordinated).npc_name, who.name);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A notable's portrait is theirs, not the body's: told while it is lent to them, taken back after.
    #[tokio::test]
    async fn a_body_lent_to_a_notable_speaks_as_their_portrait_and_then_as_itself() {
        let (b, dir) = brain(Uuid::from_u128(12)).await;
        let yaml = "format_version: 1\nof: { title: Greffier, at: M0001 }\ntold: Tu connais chacun par son numéro.\n\
                    dodges: [{ about: [registre], say: Le registre ne sort pas d'ici. }]\nbackstage: { secrets: Il le falsifie. }";
        let p = Arc::new(portrait::Portrait::parse(yaml).unwrap());
        b.shared.board.portraits.write().unwrap().insert("greffier".into(), p);
        let mut l = b.begin("me", false, None, None).unwrap();
        let own = l.spec.llm.as_ref().and_then(|c| c.persona.clone());
        let lent = |v: Value| {
            let f = json!({ "position": { "x": 1.0, "y": 0.0, "z": 0.0 }, "lent": v });
            crate::horizon::messages::GorcFrame {
                kind: crate::horizon::messages::GorcKind::ZoneEnter,
                channel: 0,
                object_id: "me".into(),
                object_type: "player".into(),
                player_id: None,
                timestamp: None,
                sub_event: None,
                data: f,
            }
        };
        l.world.apply(&lent(json!({ "c": 3, "v": "v", "s": 7,
            "o": { "id": Uuid::from_u128(9), "n": "M0001", "t": "Greffier", "f": true } })));
        assert!(b.lent_tick(&mut l), "lent");
        let told = format!("{:?}", l.spec.llm);
        assert!(told.contains("par son numéro") && !told.contains("falsifie"), "{told}");
        assert!(l.spec.dialogues.lock().unwrap().has("dodge_portrait0_0"));
        l.world.apply(&lent(json!({ "c": 4, "v": "v", "s": 7,
            "p": [{ "c": 3, "g": "m", "t": "Greffier", "k": "town_hall" }] })));
        assert!(b.lent_tick(&mut l), "lent to a neighbour of theirs");
        let clerk = citizen::name_of(7, 3, false);
        assert!(format!("{:?}", l.spec.llm).contains(&format!("{clerk} (Greffier")), "whom the neighbour knows");
        assert!(l.spec.dialogues.lock().unwrap().has("who_0"), "and names with no model");
        assert!(!l.spec.dialogues.lock().unwrap().has("dodge_portrait0_0"));
        // What it lives with a player is kept for that citizen, and read again when the player comes back.
        let player = "3f1c0000-0000-4000-8000-000000000001";
        let mut near = lent(Value::Null);
        near.object_id = player.into();
        near.data = json!({ "position": { "x": 2.0, "y": 0.0, "z": 0.0 } });
        l.world.apply(&near);
        b.know_stories(&mut l).await;
        assert!(l.spec.dialogues.lock().unwrap().story.knows_of(player));
        let _ = l.spec.dialogues.lock().unwrap().heard(player, "bonjour", Instant::now(), &Default::default());
        b.know_stories(&mut l).await;
        let whose = l.spec.llm.as_ref().and_then(|c| c.remembers_as).unwrap();
        assert_eq!(b.shared.store.story(whose, player).await.unwrap()["days"], 1.0);
        l.world.apply(&lent(Value::Null));
        assert!(!b.lent_tick(&mut l), "handed back");
        b.know_stories(&mut l).await;
        assert!(
            l.spec.dialogues.lock().unwrap().story.of(player).get("days").is_none(),
            "that citizen's, not the body's"
        );
        assert_eq!(l.spec.llm.as_ref().and_then(|c| c.persona.clone()), own);
        assert!(!l.spec.dialogues.lock().unwrap().has("dodge_portrait0_0"));
        assert!(!l.spec.dialogues.lock().unwrap().has("who_0"));
        std::fs::remove_dir_all(dir).ok();
    }
}
