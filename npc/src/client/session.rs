//! The NPC's game session: the service's runtime without its database,
//! schedule, depots and manual tasks. Same arbitration, same actions.

use std::{sync::Arc, time::Duration};

use rand::{SeedableRng, rngs::StdRng};
use tokio::{task::JoinHandle, time};
use tracing::{info, warn};
use uuid::Uuid;

use super::{Client, auth};
use crate::{
    actions::{ActionContext, ActionRegistry, go_to_place::{HOME_PARENT_KEY, HOME_POSITION_KEY}},
    depot::DepotRole,
    error::Result,
    gateway::{exec, slot::MoveOutcome},
    horizon::{
        client::{HorizonClient, HorizonReceiver, HorizonSender},
        messages::StandardizedFrame,
    },
    npc::{spec::NpcSpec, state::NpcState},
    world::view::WorldView,
};

/// Play until the process ends, reconnecting as needed.
pub async fn run(client: Arc<Client>) -> Result<()> {
    let cfg = &client.cfg.base;
    let mut backoff = cfg.reconnect_backoff_initial_ms;
    loop {
        // Never in game without the gateway knowing (it may bar this account).
        while client.moderation.channel_lost() {
            time::sleep(Duration::from_millis(200)).await;
        }
        let session = async {
            let token = client.tokens.token().await?;
            let id = auth::subject(&token)?;
            let s = HorizonClient::connect_with_config(cfg, &token).await?;
            Ok::<_, crate::error::NpcError>((id, s))
        };
        match session.await {
            Ok((id, (sender, receiver, my_uuid))) => {
                backoff = cfg.reconnect_backoff_initial_ms;
                info!(%my_uuid, "in game");
                let sender = sender.moderated(Arc::clone(&client.moderation));
                play(&client, id, &my_uuid, sender, receiver).await?;
                client.status.send_replace(None);
                drop(client.moderation.take_command());
                warn!("Horizon session lost; reconnecting");
            }
            Err(e) => warn!(error = %e, backoff_ms = backoff, "cannot enter the game; retrying"),
        }
        time::sleep(Duration::from_millis(backoff)).await;
        backoff = backoff.saturating_mul(2).min(cfg.reconnect_backoff_max_ms);
    }
}

struct Running {
    handle: JoinHandle<()>,
    name: String,
}

/// Aborts what is in flight when the session ends, however it ends.
#[derive(Default)]
struct Tasks {
    slot: Option<Running>,
    chat: Option<JoinHandle<()>>,
}

impl Drop for Tasks {
    fn drop(&mut self) {
        if let Some(r) = &self.slot {
            r.handle.abort();
        }
        if let Some(h) = &self.chat {
            h.abort();
        }
    }
}

async fn play(
    client: &Arc<Client>,
    id: Uuid,
    my_uuid: &str,
    sender: HorizonSender,
    mut receiver: HorizonReceiver,
) -> Result<()> {
    let cfg = &client.cfg.base;
    let spec: NpcSpec = client.def.to_spec(my_uuid)?;
    let world = Arc::new(WorldView::new(my_uuid.to_string()));
    let state = Arc::new(NpcState::new());
    let registry = Arc::new(ActionRegistry::from_spec(&spec, client.llm.as_ref()));
    let mut tasks = Tasks::default();
    let mut ticker = time::interval_at(
        time::Instant::now() + Duration::from_millis(cfg.action_startup_delay_ms),
        Duration::from_millis(cfg.tick_interval_ms),
    );
    ticker.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let make_ctx = || ActionContext {
        npc_name: client.def.name.clone(),
        world: Arc::clone(&world),
        state: Arc::clone(&state),
        send: sender.clone(),
        rng: StdRng::from_entropy(),
        allowed_actions: None,
        depot_role: DepotRole::Uncoordinated,
        npc_id: Some(id),
    };

    loop {
        tokio::select! {
            frame = receiver.recv() => match frame {
                Some(StandardizedFrame::Gorc(g)) => {
                    let _ = world.apply(&g);
                }
                Some(StandardizedFrame::Error { message }) => {
                    warn!(%message, "Horizon error");
                    return Ok(());
                }
                Some(_) => {}
                None => return Ok(()),
            },
            _ = ticker.tick() => {
                remember_home(&world, &state);
                if tasks.slot.as_ref().is_some_and(|r| r.handle.is_finished()) {
                    tasks.slot = None;
                }
                // Moderation first (`Override`): it takes the slot from any action.
                if let Some(cmd) = client.moderation.take_command() {
                    match exec::resolve(&cmd.kind, &spec, &state, &world) {
                        Err(why) => {
                            let _ = cmd.done.send(MoveOutcome::Refused(why));
                        }
                        Ok(target) => {
                            if let Some(h) = tasks.chat.take() {
                                h.abort();
                            }
                            if let Some(r) = tasks.slot.take() {
                                r.handle.abort();
                                let _ = r.handle.await;
                            }
                            let ctx = make_ctx();
                            let name = format!("moderation:{}", cmd.kind.name());
                            let handle = tokio::spawn(async move {
                                let out = exec::run(&ctx, &cmd.kind, target).await;
                                let _ = cmd.done.send(out);
                            });
                            tasks.slot = Some(Running { handle, name });
                        }
                    }
                }
                if let Some(r) = &tasks.slot {
                    // Still answers aloud while something else holds the slot.
                    let free = tasks.chat.as_ref().is_none_or(|h| h.is_finished());
                    if r.name != "llm_turn" && free {
                        let mut ctx = make_ctx();
                        if let Some(a) = registry.chat_candidate(&ctx) {
                            tasks.chat = Some(tokio::spawn(async move {
                                if let Err(e) = a.run_chat(&mut ctx).await {
                                    warn!(error = %e, "spoken answer failed");
                                }
                            }));
                        }
                    }
                } else if let Some(action) = registry.pick(&make_ctx()) {
                    let name = action.name();
                    registry.mark_started(name);
                    let timeout = registry.timing_of(name).and_then(|t| t.timeout).unwrap_or(Duration::MAX);
                    let (mut ctx, reg) = (make_ctx(), Arc::clone(&registry));
                    let handle = tokio::spawn(async move {
                        match time::timeout(timeout, action.run(&mut ctx)).await {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => warn!(action = name, error = %e, "action failed"),
                            Err(_) => warn!(action = name, "action timed out"),
                        }
                        reg.mark_finished(name);
                    });
                    tasks.slot = Some(Running { handle, name: name.to_string() });
                }
                let doing = tasks.slot.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| "idle".into());
                client.status.send_replace(Some(doing));
            }
        }
    }
}

/// An NPC spawns at home: its first known position, as in the service.
fn remember_home(world: &WorldView, state: &NpcState) {
    if state.get(HOME_POSITION_KEY).is_some() {
        return;
    }
    let Some(v) = world.my_position().and_then(|p| serde_json::to_value(p).ok()) else { return };
    state.set(HOME_POSITION_KEY, v);
    if let Some(parent) = world.my_parent() {
        state.set(HOME_PARENT_KEY, serde_json::json!(parent));
    }
}
