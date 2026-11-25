//! The game session of a remote NPC. The gateway holds it, with the NPC's
//! token; the client's acts are checked here and moderation has the last word.

use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rand::{SeedableRng, rngs::StdRng};
use tokio::{sync::mpsc, task::JoinHandle, time};
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{
    act::{Act, Bucket},
    control::ServerMessage,
    exec,
    slot::{Moderation, MoveOutcome},
    view::Tracker,
};
use crate::{
    actions::{ActionContext, go_to_place::{HOME_PARENT_KEY, HOME_POSITION_KEY}},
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
const HEARTBEAT: Duration = Duration::from_secs(10);
/// A client this far behind is cut rather than left with a wrong world.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// What the admin API reads of a body.
#[derive(Default)]
pub struct Live {
    pub moderation: Arc<Moderation>,
    pub in_game: AtomicBool,
    pub action: RwLock<Option<String>>,
}

pub struct Body {
    pub svc: Arc<Services>,
    pub id: Uuid,
    pub login: String,
    pub spec: NpcSpec,
    pub live: Arc<Live>,
    pub out: mpsc::Sender<ServerMessage>,
}

/// Why a body stopped for good.
pub type Ended = &'static str;

impl Body {
    /// Keep the NPC in game until its client is gone.
    pub async fn run(&self, acts: &mut mpsc::Receiver<(u64, Act)>) -> Ended {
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
                Err(e) => warn!(npc = %self.login, error = %e, backoff_ms = backoff, "remote NPC cannot enter the game"),
            }
            // Nothing done while out of game counts.
            let pause = time::sleep(Duration::from_millis(backoff));
            tokio::pin!(pause);
            loop {
                tokio::select! {
                    _ = &mut pause => break,
                    a = acts.recv() => match a {
                        None => return "client gone",
                        Some((act_id, _)) => {
                            let refused = Some("out of game".into());
                            let _ = self.out.try_send(ServerMessage::ActResult { act_id, refused });
                        }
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

    async fn tell(&self, m: ServerMessage) -> bool {
        matches!(time::timeout(SEND_TIMEOUT, self.out.send(m)).await, Ok(Ok(())))
    }

    /// One game session. `Ok`: lost, enter again.
    async fn play(
        &self,
        sender: HorizonSender,
        mut receiver: HorizonReceiver,
        me: &str,
        acts: &mut mpsc::Receiver<(u64, Act)>,
    ) -> Result<(), Ended> {
        let world = Arc::new(WorldView::new(me.to_string()));
        let state = Arc::new(NpcState::new());
        let mut tracker = Tracker::default();
        let mut gate = Gate::default();
        let mut over: Option<Override> = None;
        let mut status = None;
        let mut beat = Instant::now();
        let mut tick = time::interval(VIEW_EVERY);
        tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        if !self.tell(ServerMessage::Welcome { player_id: me.into() }).await {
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
                act = acts.recv() => {
                    let Some((act_id, act)) = act else { return Err("client gone") };
                    let refused = gate.admit(&act, self, &state, &world, over.is_some()).err();
                    if let Some(why) = refused {
                        debug!(npc = %self.login, ?act, why, "act refused");
                    } else {
                        // As the service's own actions do: a past arrival is spent.
                        if matches!(act, Act::AckArrived { .. } | Act::GoTo { .. }) {
                            world.clear_arrived();
                        }
                        if sender.send("player", "client_action", act.to_message(me)).await.is_err() {
                            return Ok(());
                        }
                    }
                    let _ = self.out.try_send(ServerMessage::ActResult { act_id, refused: refused.map(Into::into) });
                }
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
                                *self.live.action.write().unwrap() = Some(format!("moderation:{}", cmd.kind.name()));
                                let ctx = ActionContext {
                                    npc_name: self.login.clone(),
                                    world: Arc::clone(&world),
                                    state: Arc::clone(&state),
                                    send: sender.clone(),
                                    rng: StdRng::from_entropy(),
                                    allowed_actions: None,
                                    depot_role: DepotRole::Uncoordinated,
                                    npc_id: Some(self.id),
                                };
                                over = Some(Override(tokio::spawn(async move {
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

struct Gate {
    say: Bucket,
    other: Bucket,
}

impl Default for Gate {
    fn default() -> Self {
        Self { say: Bucket::new(1.0, 3.0), other: Bucket::new(5.0, 10.0) }
    }
}

impl Gate {
    fn admit(&mut self, act: &Act, b: &Body, state: &NpcState, world: &WorldView, held: bool) -> Result<(), &'static str> {
        let bucket = if act.is_speech() { &mut self.say } else { &mut self.other };
        if !bucket.take(Instant::now()) {
            return Err("too many acts");
        }
        if act.is_speech() && b.live.moderation.is_silenced() {
            return Err("silenced");
        }
        if !act.is_speech() && held {
            return Err("held by moderation");
        }
        act.check(world, &exec::Live::new(&b.spec, state, world))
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
