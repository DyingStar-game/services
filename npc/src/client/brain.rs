//! The NPC's brain: perception comes from the gateway, the service's own
//! actions decide (dialogue, planner, strolls), and what they send leaves as
//! typed acts. Same arbitration as in the service.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use rand::{SeedableRng, rngs::StdRng};
use serde_json::Value;
use tokio::{sync::{mpsc, oneshot}, task::JoinHandle, time};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{definition::Definition, memory::LocalMemory, routine::{Clock, Routine}};
use crate::{
    actions::{ActionContext, ActionRegistry},
    depot::DepotRole,
    gateway::{
        act::Act,
        body::remember_home,
        exec,
        gate::{Gate, Perceived, Situation},
        control::{AckResult, ClientMessage, PROTOCOL_VERSION, QueryKind, ServerMessage},
        link::Link,
        now_s,
        order::{Order, OrderKind},
        skill::Desk,
        slot::Moderation,
        view::Mirror,
    },
    horizon::client::HorizonSender,
    llm::LlmRuntime,
    npc::{spec::NpcSpec, state::{NpcState, NpcStatus}},
    world::view::WorldView,
};

const TICK: Duration = Duration::from_millis(200);
const STATE_EVERY: Duration = Duration::from_secs(10);
const STATS_EVERY: Duration = Duration::from_secs(30);
/// Let the view fill before acting on it.
const SETTLE: Duration = Duration::from_secs(5);
/// The gateway beats every 10 s.
const SILENT: Duration = Duration::from_secs(45);

pub struct Brain {
    pub npc: Uuid,
    pub def: Definition,
    pub memory: Arc<LocalMemory>,
    pub llm: Option<Arc<LlmRuntime>>,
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

/// One game session as the brain lives it; dropping it stops what is in flight.
struct Life {
    id: Option<Uuid>,
    spec: NpcSpec,
    vehicles: bool,
    world: Arc<WorldView>,
    state: Arc<NpcState>,
    registry: Arc<ActionRegistry>,
    mirror: Mirror,
    since: Instant,
    slot: Option<Running>,
    chat: Option<JoinHandle<()>>,
}

impl Life {
    fn halt(&mut self) {
        if let Some(r) = self.slot.take() {
            r.handle.abort();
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
        let (desk, mut calls) = Desk::new();
        let sender = sender.with_desk(desk);
        let mut skills: HashMap<u64, oneshot::Sender<Option<Value>>> = HashMap::new();

        let routine = self.def.schedule.as_ref().map(|t| Routine::new(t, &self.def.action_profile));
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
                        Some(ServerMessage::Roster { .. }) => return End::Lost,
                        Some(ServerMessage::Welcome { player_id, vehicles }) => {
                            info!(%player_id, vehicles, "in game");
                            sent.clear();
                            skills.clear();
                            life = match self.begin(&player_id, vehicles) {
                                Ok(l) => Some(l),
                                Err(e) => return End::Refused(e.to_string()),
                            };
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
                            let ack = ClientMessage::Ack { result: self.obey(&o), order_id: o.order_id };
                            let _ = link.tx.try_send(ack);
                        }
                        Some(ServerMessage::Query { query_id, kind, page, moderator }) => {
                            info!(%moderator, "moderation reads this NPC's memory");
                            let _ = link.tx.try_send(self.answer(query_id, kind, page));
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
                _ = tick.tick() => {
                    if !cancel_dropped(&mut skills, &link.tx).await {
                        return End::Lost;
                    }
                    if let (false, Some(l)) = (held, life.as_mut()) {
                        let now = clock.map(|c| c.now());
                        let mut allowed = None;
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
                        // With a timetable, nothing is done before the time is known.
                        if routine.is_none() || now.is_some() {
                            self.think(l, &sender, allowed);
                        }
                    }
                }
                _ = state_tick.tick() => {
                    let action = life.as_ref().map(|l| l.slot.as_ref().map_or("idle", |r| r.name).to_string());
                    let _ = link.tx.try_send(ClientMessage::State {
                        action,
                        muted: moderation.is_silenced(),
                        last_say: None,
                        model_latency_ms: None,
                    });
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

    fn begin(&self, player_id: &str, vehicles: bool) -> crate::error::Result<Life> {
        let spec = self.def.to_spec(player_id, vehicles)?;
        Ok(Life {
            id: player_id.parse().ok(),
            vehicles,
            world: Arc::new(WorldView::new(player_id.into())),
            state: Arc::new(NpcState::new()),
            registry: Arc::new(ActionRegistry::from_spec(&spec, self.llm.as_ref())),
            spec,
            mirror: Mirror::default(),
            since: Instant::now(),
            slot: None,
            chat: None,
        })
    }

    fn think(&self, l: &mut Life, sender: &HorizonSender, allowed: Option<HashSet<String>>) {
        remember_home(&l.world, &l.state);
        if l.slot.as_ref().is_some_and(|r| r.handle.is_finished()) {
            l.slot = None;
        }
        if l.since.elapsed() < SETTLE || l.world.my_position().is_none() {
            return;
        }
        let mut ctx = ActionContext {
            npc_name: self.def.name.clone(),
            world: Arc::clone(&l.world),
            state: Arc::clone(&l.state),
            send: sender.clone(),
            rng: StdRng::from_entropy(),
            allowed_actions: allowed,
            depot_role: DepotRole::Uncoordinated,
            npc_id: l.id,
        };
        if let Some(r) = &l.slot {
            // Still answers aloud while something else holds the slot.
            if r.name != "llm_turn" && l.chat.as_ref().is_none_or(|h| h.is_finished()) {
                if let Some(a) = l.registry.chat_candidate(&ctx) {
                    l.chat = Some(tokio::spawn(async move {
                        if let Err(e) = a.run_chat(&mut ctx).await {
                            warn!(error = %e, "spoken answer failed");
                        }
                    }));
                }
            }
            return;
        }
        let Some(action) = l.registry.pick(&ctx) else { return };
        let name = action.name();
        l.registry.mark_started(name);
        let timeout = l.registry.timing_of(name).and_then(|t| t.timeout).unwrap_or(Duration::MAX);
        let reg = Arc::clone(&l.registry);
        let handle = tokio::spawn(async move {
            match time::timeout(timeout, action.run(&mut ctx)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => warn!(action = name, error = %e, "action failed"),
                Err(_) => warn!(action = name, "action timed out"),
            }
            reg.mark_finished(name);
        });
        l.slot = Some(Running { handle, name });
    }

    fn answer(&self, query_id: String, kind: QueryKind, page: Option<String>) -> ClientMessage {
        let (data, next_page) = match kind {
            QueryKind::MemoryList { filter } => {
                let (notes, next) = self.memory.list(filter.as_deref(), page.as_deref());
                (serde_json::json!(notes), next)
            }
            QueryKind::MemoryGet { memory_id } => (serde_json::json!(self.memory.get(&memory_id)), None),
        };
        ClientMessage::QueryResult { query_id, data, next_page }
    }

    /// Silence, movement and sanctions are the gateway's own doing; only the
    /// memory lives here.
    fn obey(&self, o: &Order) -> AckResult {
        info!(order = o.kind.name(), moderator = %o.moderator, reason = ?o.reason, "moderation order");
        if o.expires_at.is_some_and(|t| now_s() > t) {
            return AckResult::Refused;
        }
        match &o.kind {
            OrderKind::Forget { memory_id } => match self.memory.forget(memory_id.as_deref()) {
                Ok(n) if n > 0 || memory_id.is_none() => AckResult::Done,
                _ => AckResult::Failed,
            },
            _ => AckResult::Refused,
        }
    }
}
