//! The game session of a remote NPC. The gateway holds it, with the NPC's
//! token; the client's acts are checked here and moderation has the last word.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    time::{Duration, Instant},
};

use rand::{rngs::StdRng, SeedableRng};
use tokio::{sync::mpsc, task::JoinHandle, time};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{
    act::Act,
    control::{GameClock, ServerMessage},
    exec,
    gate::{Gate, Situation},
    skill::{self, Running, Skill},
    slot::{Moderation, MoveOutcome},
    view::Tracker,
};
use crate::{
    actions::{
        go_to_place::{HOME_PARENT_KEY, HOME_POSITION_KEY},
        ActionContext,
    },
    depot::DepotRole,
    horizon::{
        client::{HorizonClient, HorizonReceiver, HorizonSender},
        messages::StandardizedFrame,
    },
    npc::{manager::Services, spec::NpcSpec, state::NpcState},
    world::view::WorldView,
};

/// How often the client's view is refreshed.
const VIEW_EVERY: Duration = Duration::from_millis(200);
/// Keeps the clients' clocks from drifting.
const CLOCK_EVERY: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_secs(10);
/// A client this far behind is cut rather than left with a wrong world.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// What the admin API reads of a body.
#[derive(Default)]
pub struct Live {
    pub moderation: Arc<Moderation>,
    pub in_game: AtomicBool,
    pub action: RwLock<Option<String>>,
    /// What the gateway refused of its client, by reason: a model that loops hits
    /// `too many acts` over and over.
    pub refused: std::sync::Mutex<std::collections::BTreeMap<String, u64>>,
}

impl Live {
    pub fn note_refusal(&self, why: &str) {
        *self.refused.lock().unwrap().entry(why.to_string()).or_default() += 1;
    }
}

pub struct Body {
    pub svc: Arc<Services>,
    pub id: Uuid,
    pub login: String,
    /// Its planet (its clock); `None` = the service's default.
    pub planet: Option<String>,
    /// Bare: its name and id only, what it does is its client's.
    pub spec: NpcSpec,
    /// Vehicle skills are granted.
    pub vehicles: bool,
    /// The rates its token sets.
    pub limits: super::gate::Limits,
    /// The other remote NPCs' channels, for an invitation to talk.
    pub others: Arc<super::remote::RemoteRegistry>,
    pub live: Arc<Live>,
    pub out: mpsc::Sender<ServerMessage>,
}

/// What a client asks of its NPC.
pub enum Request {
    Act(u64, Act),
    Skill(u64, Skill),
    Cancel(u64),
}

/// Why a body stopped for good.
pub type Ended = &'static str;

impl Body {
    /// Keep the NPC in game until its client is gone.
    pub async fn run(&self, acts: &mut mpsc::Receiver<Request>) -> Ended {
        let cfg = &self.svc.config;
        let mut backoff = cfg.reconnect_backoff_initial_ms;
        loop {
            match self.enter().await {
                Ok((sender, receiver, me)) => {
                    backoff = cfg.reconnect_backoff_initial_ms;
                    info!(npc = %self.login, "remote NPC in game");
                    let sender = sender.moderated(Arc::clone(&self.live.moderation));
                    self.live.in_game.store(true, Ordering::Relaxed);
                    let r = self.play(sender, receiver, &me, acts).await;
                    self.leave();
                    if let Err(why) = r {
                        return why;
                    }
                    if !self.tell(ServerMessage::OutOfGame).await {
                        return "client too slow";
                    }
                }
                Err(e) => {
                    warn!(npc = %self.login, error = %e, backoff_ms = backoff, "remote NPC cannot enter the game")
                }
            }
            // Nothing done while out of game counts.
            let pause = time::sleep(Duration::from_millis(backoff));
            tokio::pin!(pause);
            loop {
                tokio::select! {
                    _ = &mut pause => break,
                    a = acts.recv() => match a {
                        None => return "client gone",
                        Some(Request::Act(id, _) | Request::Skill(id, _)) => self.refuse(id, "out of game"),
                        Some(Request::Cancel(_)) => {}
                    },
                }
            }
            backoff = backoff.saturating_mul(2).min(cfg.reconnect_backoff_max_ms);
        }
    }

    async fn enter(&self) -> crate::error::Result<(HorizonSender, HorizonReceiver, String)> {
        let token = self.svc.tokens.token_for(self.id, &self.login).await?;
        HorizonClient::connect_with_config(&self.svc.config, &token).await
    }

    fn leave(&self) {
        self.live.in_game.store(false, Ordering::Relaxed);
        *self.live.action.write().unwrap() = None;
        // An order left unread is answered "failed" by dropping it.
        drop(self.live.moderation.take_command());
    }

    fn now(&self, held: bool, busy: bool) -> Situation {
        Situation { silenced: self.live.moderation.is_silenced(), held, busy, vehicles: self.vehicles }
    }

    fn refuse(&self, act_id: u64, why: &str) {
        self.live.note_refusal(why);
        let m = ServerMessage::ActResult { act_id, refused: Some(why.into()), outcome: None };
        let _ = self.out.try_send(m);
    }

    async fn tell(&self, m: ServerMessage) -> bool {
        matches!(time::timeout(SEND_TIMEOUT, self.out.send(m)).await, Ok(Ok(())))
    }

    /// One game session. `Ok`: lost, enter again.
    async fn play(
        &self,
        sender: HorizonSender,
        mut receiver: HorizonReceiver,
        me: &str,
        acts: &mut mpsc::Receiver<Request>,
    ) -> Result<(), Ended> {
        let world = Arc::new(WorldView::new(me.to_string()));
        let state = Arc::new(NpcState::new());
        let mut tracker = Tracker::new(self.vehicles);
        let (skill_tx, mut skill_rx) = mpsc::channel::<skill::Ended>(8);
        let mut skill: Option<Running> = None;
        // A braking under way; the next thing done with the vehicle waits for it.
        let mut braking: Option<JoinHandle<()>> = None;
        let make_ctx = || ActionContext {
            npc_name: self.login.clone(),
            world: Arc::clone(&world),
            state: Arc::clone(&state),
            send: sender.clone(),
            rng: StdRng::from_entropy(),
            allowed_actions: None,
            depot_role: DepotRole::Uncoordinated,
            npc_id: Some(self.id),
        };
        let mut gate = Gate::with_limits(&self.limits);
        let mut over: Option<Override> = None;
        let mut status = None;
        let mut beat = Instant::now();
        let mut tick = time::interval(VIEW_EVERY);
        tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let (_, _, clock) = self.svc.clock_for(self.planet.as_deref()).await;
        if !self.tell(ServerMessage::Clock(GameClock::read(&clock))).await {
            return Err("client too slow");
        }
        let mut clock_sent = Instant::now();
        if !self
            .tell(ServerMessage::Welcome {
                player_id: me.into(),
                vehicles: self.vehicles,
                latest_client: std::env::var("NPC_CLIENT_LATEST").ok().filter(|v| !v.trim().is_empty()),
            })
            .await
        {
            return Err("client too slow");
        }
        loop {
            tokio::select! {
                frame = receiver.recv() => match frame {
                    Some(StandardizedFrame::Gorc(g)) => {
                        let _ = world.apply(&g);
                    }
                    Some(StandardizedFrame::Error { message }) => {
                        warn!(npc = %self.login, %message, "Horizon error");
                        return Ok(());
                    }
                    Some(_) => {}
                    None => return Ok(()),
                },
                Some((act_id, outcome)) = skill_rx.recv() => {
                    if skill.as_ref().is_some_and(|r| r.act_id == act_id) {
                        skill = None;
                        *self.live.action.write().unwrap() = None;
                        // What the skill changed comes first: the client's next step
                        // is judged on it (seated, then start the engine).
                        if let (Some(d), _) = tracker.step(&world, Instant::now()) {
                            if !self.tell(ServerMessage::View(d)).await {
                                return Err("client too slow");
                            }
                        }
                        if !self.tell(ServerMessage::ActResult { act_id, refused: None, outcome }).await {
                            return Err("client too slow");
                        }
                    }
                }
                req = acts.recv() => match req {
                    None => return Err("client gone"),
                    Some(Request::Cancel(id)) => {
                        if skill.as_ref().is_some_and(|r| r.act_id == id) {
                            info!(npc = %self.login, skill = skill.as_ref().map(|r| r.name), "skill cancelled");
                            braking = skill.take().and_then(|mut r| r.cut()).or(braking);
                            *self.live.action.write().unwrap() = None;
                        }
                    }
                    Some(Request::Skill(act_id, s)) => {
                        match gate.skill(&s, &world, &self.now(over.is_some(), skill.is_some())) {
                            Err(why) => self.refuse(act_id, why),
                            Ok(()) => {
                                // Braking interrupts whatever is under way.
                                if let Some(mut old) = skill.take() {
                                    braking = old.cut().or(braking);
                                    self.refuse(old.act_id, "interrupted");
                                }
                                info!(npc = %self.login, skill = ?s, "skill");
                                *self.live.action.write().unwrap() = Some(s.name().into());
                                skill = Some(Running::start(act_id, s, make_ctx(), make_ctx(), braking.take(), skill_tx.clone()));
                            }
                        }
                    }
                    Some(Request::Act(act_id, act)) => {
                        if let Err(why) = gate.act(
                            &act,
                            &world,
                            &exec::Live::new(&self.spec, &state, &world),
                            &self.now(over.is_some(), skill.is_some()),
                        ) {
                            debug!(npc = %self.login, ?act, why, "act refused");
                            self.refuse(act_id, why);
                            continue;
                        }
                        // An invitation goes to the other NPC's client, never to the game.
                        if let Act::Invite { to } = &act {
                            let delivered = to
                                .parse()
                                .ok()
                                .and_then(|id| self.others.get(id))
                                .is_some_and(|r| r.tell(ServerMessage::Invited { from: me.to_string() }));
                            debug!(npc = %self.login, %to, delivered, "invitation to talk");
                            let _ = self.out.try_send(ServerMessage::ActResult { act_id, refused: None, outcome: Some(serde_json::json!(delivered)) });
                            continue;
                        }
                        // As the service's own actions do: a past arrival is spent.
                        if matches!(act, Act::AckArrived { .. } | Act::GoTo { .. }) {
                            world.clear_arrived();
                        }
                        if sender.send("player", "client_action", act.to_message(me)).await.is_err() {
                            return Ok(());
                        }
                        let _ = self.out.try_send(ServerMessage::ActResult { act_id, refused: None, outcome: None });
                    }
                },
                _ = tick.tick() => {
                    remember_home(&world, &state);
                    if over.as_ref().is_some_and(|o| o.0.is_finished()) {
                        over = None;
                        *self.live.action.write().unwrap() = None;
                    }
                    if let Some(cmd) = self.live.moderation.take_command() {
                        match exec::resolve(&cmd.kind, &self.spec, &state, &world) {
                            Err(why) => {
                                let _ = cmd.done.send(MoveOutcome::Refused(why));
                            }
                            Ok(target) => {
                                drop(over.take());
                                if let Some(mut old) = skill.take() {
                                    braking = old.cut().or(braking);
                                    self.refuse(old.act_id, "held by moderation");
                                }
                                *self.live.action.write().unwrap() = Some(format!("moderation:{}", cmd.kind.name()));
                                let ctx = make_ctx();
                                let after = braking.take();
                                over = Some(Override(tokio::spawn(async move {
                                    if let Some(b) = after {
                                        let _ = b.await;
                                    }
                                    let out = exec::run(&ctx, &cmd.kind, target).await;
                                    let _ = cmd.done.send(out);
                                })));
                            }
                        }
                    }
                    let now_status = (self.live.moderation.is_silenced(), over.is_some());
                    if status != Some(now_status) || beat.elapsed() >= HEARTBEAT {
                        status = Some(now_status);
                        beat = Instant::now();
                        let (silenced, held) = now_status;
                        if !self.tell(ServerMessage::Status { silenced, held }).await {
                            return Err("client too slow");
                        }
                    }
                    if clock_sent.elapsed() >= CLOCK_EVERY {
                        clock_sent = Instant::now();
                        let _ = self.out.try_send(ServerMessage::Clock(GameClock::read(&clock)));
                    }
                    let (delta, motion) = tracker.step(&world, Instant::now());
                    if let Some(d) = delta {
                        if !self.tell(ServerMessage::View(d)).await {
                            return Err("client too slow");
                        }
                    }
                    if let Some(m) = motion {
                        let _ = self.out.try_send(ServerMessage::Motion(m));
                    }
                }
            }
        }
    }
}

/// A moderation order under way; dropping it stops it.
struct Override(JoinHandle<()>);

impl Drop for Override {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// An NPC spawns at home: its first known position.
pub fn remember_home(world: &WorldView, state: &NpcState) {
    if state.get(HOME_POSITION_KEY).is_some() {
        return;
    }
    let Some(v) = world.my_position().and_then(|p| serde_json::to_value(p).ok()) else { return };
    state.set(HOME_POSITION_KEY, v);
    if let Some(parent) = world.my_parent() {
        state.set(HOME_PARENT_KEY, serde_json::json!(parent));
    }
}
