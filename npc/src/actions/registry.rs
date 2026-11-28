use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use super::{Action, ActionContext, ActionTiming};
use crate::npc::spec::NpcSpec;

/// Per-session scheduling bookkeeping for one action. Reset whenever the
/// registry is rebuilt (i.e. every Horizon session).
#[derive(Default)]
struct SchedState {
    last_started: Option<Instant>,
    last_finished: Option<Instant>,
    run_count: u32,
}

/// One catalogue entry: the action, its effective (default ⊕ per-NPC override)
/// timing, and its live schedule state.
struct Entry {
    action: Arc<dyn Action>,
    timing: ActionTiming,
    sched: Mutex<SchedState>,
}

/// Holds the set of actions an NPC is allowed to run, filtered from a
/// catalogue by `NpcSpec.action_profile`, together with each action's timing
/// and per-session schedule state. The scheduler enforces timing here so
/// individual actions don't hand-roll cooldowns or once-per-session flags.
pub struct ActionRegistry {
    entries: Vec<Entry>,
}

impl ActionRegistry {
    /// Build the catalogue of every known action for one NPC. Actions that are
    /// configured per NPC read what they need from `spec`.
    pub fn catalogue(
        spec: &NpcSpec,
        llm: Option<&Arc<crate::llm::LlmRuntime>>,
    ) -> Vec<Arc<dyn Action>> {
        // Drapeau `goap` : promenade et trajet au travail passent sous le contrôle du
        // planificateur (`planned`) ; sans lui, les actions sont enregistrées telles quelles.
        let goap = spec.goap;
        let going_to_work: Arc<dyn Action> =
            Arc::new(super::going_to_work::GoingToWork::new(spec.place_where_work.clone()));
        let take_a_walk: Arc<dyn Action> =
            Arc::new(super::take_a_walk::TakeAWalk::new(spec.take_a_walk.clone()));
        let (going_to_work, take_a_walk): (Arc<dyn Action>, Arc<dyn Action>) = if goap {
            (
                Arc::new(super::planned::Planned::work(going_to_work, spec.place_where_work.is_some())),
                Arc::new(super::planned::Planned::stroll(take_a_walk)),
            )
        } else {
            (going_to_work, take_a_walk)
        };
        // Where each player stands in the NPC's dialogue trees, one state for the
        // two actions that play them (with a model, without).
        let talks = Arc::new(Mutex::new(crate::dialogue::Dialogues::new(spec.dialogues.as_ref().clone())));
        vec![
            Arc::new(super::detect_player_and_greet::DetectPlayerAndGreet::default()),
            // Dialogue par modèle local ; inerte sans bloc `llm:` ni LLM_ENABLED.
            Arc::new(super::llm_turn::LlmTurn::new(spec, llm.cloned()).with_dialogues(Arc::clone(&talks))),
            // Ses arbres de dialogue, quand aucun modèle ne les joue.
            Arc::new(super::dialogue_turn::DialogueTurn::new(talks, spec, llm.cloned())),
            Arc::new(super::go_to_point::GoToPoint::default()),
            Arc::new(super::reception_players::ReceptionPlayers::new(
                spec.place_where_work.as_ref().map(|p| p.uuid.clone()),
            )),
            going_to_work,
            Arc::new(
                super::depot_store_reception_to_temp_area::DepotStoreReceptionToTempArea::new(
                    spec.place_where_work.as_ref().map(|p| p.uuid.clone()),
                    spec.place_where_work.as_ref().map(|p| p.position),
                    spec.depot_store_reception_to_temp_area.clone(),
                ),
            ),
            Arc::new(super::depot_store_item::DepotStoreItem::new(
                spec.place_where_work.as_ref().map(|p| p.uuid.clone()),
                spec.depot_store_item.clone(),
            )),
            Arc::new(super::depot_reception_coordinator::DepotReceptionCoordinator::new(
                spec.place_where_work.as_ref().map(|p| p.uuid.clone()),
            )),
            // Schedule-driven "go to place and idle" behaviours (MVP). Each is
            // only eligible during its activity window; priority 120 sits above
            // greeting (100) so travel happens before ambient chatter, and below
            // going_to_work (200).
            //
            // `go_home` defaults to the NPC's remembered spawn position (an NPC
            // spawns in its habitation), so `home` in the roster is an optional
            // override, not a requirement.
            Arc::new(super::go_to_place::GoToPlace::new(
                "go_home",
                match spec.home.clone() {
                    Some(p) => super::go_to_place::PlaceTarget::Configured(Some(p)),
                    None => super::go_to_place::PlaceTarget::SpawnHome,
                },
                crate::npc::state::NpcStatus::GoingHome,
                crate::npc::state::NpcStatus::AtHome,
                120,
            )),
            Arc::new(super::go_to_place::GoToPlace::new(
                "go_to_meal",
                super::go_to_place::PlaceTarget::Configured(spec.meal_place.clone()),
                crate::npc::state::NpcStatus::GoingToMeal,
                crate::npc::state::NpcStatus::AtMeal,
                120,
            )),
            Arc::new(super::go_to_place::GoToPlace::new(
                "mandatory_activity",
                super::go_to_place::PlaceTarget::Configured(spec.mandatory_place.clone()),
                crate::npc::state::NpcStatus::GoingToMandatory,
                crate::npc::state::NpcStatus::DoingMandatory,
                120,
            )),
            // Suit le joueur qu'on l'a prié de suivre (jamais de lui-même).
            Arc::new(super::follow_player::FollowPlayer::default()),
            // Ambient strolling: hop to a random point nearby, pause, repeat.
            take_a_walk,
            // Mining village → garage kiosk → truck → by road → Factory village.
            Arc::new(super::drive_to_factory::DriveToFactory::new(
                spec.drive_to_factory.clone(),
            )),
            Arc::new(super::check_vehicle_components::CheckVehicleComponents),
            Arc::new(super::go_sell_object::GoSellObject),
        ]
    }

    /// Keep only catalogue entries named in the NPC's `action_profile`, and
    /// resolve each one's effective timing = code default merged with any
    /// per-NPC override in `spec.action_timing`.
    pub fn from_spec(spec: &NpcSpec, llm: Option<&Arc<crate::llm::LlmRuntime>>) -> Self {
        let entries = Self::catalogue(spec, llm)
            .into_iter()
            // Its dialogue trees are played whatever its profile says.
            .filter(|a| spec.action_profile.iter().any(|n| n == a.name()) || (a.name() == "dialogue" && !spec.dialogues.is_empty()))
            .map(|action| {
                let timing = match spec.action_timing.get(action.name()) {
                    Some(ov) => ov.apply(action.timing()),
                    None => action.timing(),
                };
                Entry {
                    action,
                    timing,
                    sched: Mutex::new(SchedState::default()),
                }
            })
            .collect();
        Self { entries }
    }

    /// Whether `entry` is past every timing gate (once / cooldown / interval)
    /// as of `now`. Cheap; does not consider `can_run`.
    fn timing_ok(entry: &Entry, now: Instant) -> bool {
        let s = entry.sched.lock().unwrap();
        if entry.timing.once && s.run_count > 0 {
            return false;
        }
        if let (Some(cd), Some(fin)) = (entry.timing.cooldown, s.last_finished) {
            if now.duration_since(fin) < cd {
                return false;
            }
        }
        if let (Some(iv), Some(start)) = (entry.timing.min_interval, s.last_started) {
            if now.duration_since(start) < iv {
                return false;
            }
        }
        true
    }

    /// Choose the highest-priority action that is past its timing gates, is
    /// permitted by the shift schedule (when one is active), and whose `can_run`
    /// returns true.
    pub fn pick(&self, ctx: &ActionContext) -> Option<Arc<dyn Action>> {
        let now = Instant::now();
        self.entries
            .iter()
            .filter(|e| Self::timing_ok(e, now))
            // Shift-schedule gate: when `allowed_actions` is set, only actions
            // the current planetary hour permits are eligible. `None` = no
            // schedule, so nothing is gated.
            .filter(|e| match &ctx.allowed_actions {
                Some(allowed) => allowed.contains(e.action.name()),
                None => true,
            })
            .filter(|e| e.action.can_run(ctx))
            .max_by_key(|e| (e.action.layer(), e.action.priority()))
            .map(|e| Arc::clone(&e.action))
    }

    /// L'action, s'il y en a une, qui peut répondre à un joueur pendant qu'une autre action
    /// occupe l'emplacement (mêmes garde-fous horaires que `pick`).
    pub fn chat_candidate(&self, ctx: &ActionContext) -> Option<Arc<dyn Action>> {
        self.entries
            .iter()
            .filter(|e| match &ctx.allowed_actions {
                Some(allowed) => allowed.contains(e.action.name()),
                None => true,
            })
            .find(|e| e.action.chat_while_busy(ctx))
            .map(|e| Arc::clone(&e.action))
    }

    /// Effective timing for an action, e.g. so the scheduler can apply its run
    /// timeout. `None` if the name is unknown to this registry.
    pub fn timing_of(&self, name: &str) -> Option<ActionTiming> {
        self.entries
            .iter()
            .find(|e| e.action.name() == name)
            .map(|e| e.timing.clone())
    }

    /// Record that an action's run has started: stamps `last_started` and bumps
    /// `run_count` (which drives the `once` gate).
    pub fn mark_started(&self, name: &str) {
        if let Some(e) = self.entries.iter().find(|e| e.action.name() == name) {
            let mut s = e.sched.lock().unwrap();
            s.last_started = Some(Instant::now());
            s.run_count += 1;
        }
    }

    /// Record that an action's run has finished: stamps `last_finished`, which
    /// drives the `cooldown` gate.
    pub fn mark_finished(&self, name: &str) {
        if let Some(e) = self.entries.iter().find(|e| e.action.name() == name) {
            e.sched.lock().unwrap().last_finished = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use async_trait::async_trait;
    use rand::{SeedableRng, rngs::StdRng};

    use super::{super::Layer, *};
    use crate::{
        error::Result, horizon::client::HorizonSender, npc::state::NpcState,
        world::view::WorldView,
    };

    /// Always-eligible action with configurable name/priority/timing.
    struct Dummy {
        name: &'static str,
        timing: ActionTiming,
    }

    #[async_trait]
    impl Action for Dummy {
        fn name(&self) -> &'static str {
            self.name
        }
        fn timing(&self) -> ActionTiming {
            self.timing.clone()
        }
        fn can_run(&self, _ctx: &ActionContext) -> bool {
            true
        }
        async fn run(&self, _ctx: &mut ActionContext) -> Result<()> {
            Ok(())
        }
    }

    /// Dummy rangé dans une couche donnée.
    struct Layered {
        name: &'static str,
        layer: Layer,
        priority: i32,
    }

    #[async_trait]
    impl Action for Layered {
        fn name(&self) -> &'static str {
            self.name
        }
        fn layer(&self) -> Layer {
            self.layer
        }
        fn priority(&self) -> i32 {
            self.priority
        }
        fn can_run(&self, _ctx: &ActionContext) -> bool {
            true
        }
        async fn run(&self, _ctx: &mut ActionContext) -> Result<()> {
            Ok(())
        }
    }

    fn registry_of(actions: Vec<Layered>) -> ActionRegistry {
        ActionRegistry {
            entries: actions
                .into_iter()
                .map(|a| Entry {
                    timing: ActionTiming::default(),
                    action: Arc::new(a),
                    sched: Mutex::new(SchedState::default()),
                })
                .collect(),
        }
    }

    #[test]
    fn a_higher_layer_beats_a_higher_priority_in_a_lower_one() {
        let r = registry_of(vec![
            Layered { name: "work", layer: Layer::Routine, priority: 200 },
            Layered { name: "player_request", layer: Layer::Goal, priority: 1 },
            Layered { name: "stroll", layer: Layer::Ambient, priority: 999 },
        ]);
        assert_eq!(r.pick(&dummy_ctx()).unwrap().name(), "player_request", "but explicite > routine");
        let r = registry_of(vec![
            Layered { name: "work", layer: Layer::Routine, priority: 1 },
            Layered { name: "stroll", layer: Layer::Ambient, priority: 999 },
        ]);
        assert_eq!(r.pick(&dummy_ctx()).unwrap().name(), "work", "routine > ambiance, même à priorité plus basse");
    }

    #[test]
    fn priority_still_ranks_actions_within_a_layer() {
        let r = registry_of(vec![
            Layered { name: "meal", layer: Layer::Routine, priority: 120 },
            Layered { name: "work", layer: Layer::Routine, priority: 200 },
            Layered { name: "greet", layer: Layer::Routine, priority: 100 },
        ]);
        assert_eq!(r.pick(&dummy_ctx()).unwrap().name(), "work");
    }

    #[test]
    fn existing_actions_without_a_layer_keep_their_old_ordering() {
        // `Dummy` ne déclare pas de couche : tous en Routine, donc départagés par la priorité seule.
        let a = Dummy { name: "a", timing: ActionTiming::default() };
        assert_eq!(a.layer(), Layer::Routine);
    }

    /// Action qui sait répondre pendant qu'une autre tient l'emplacement.
    struct Chatty {
        name: &'static str,
        chatty: bool,
    }

    #[async_trait]
    impl Action for Chatty {
        fn name(&self) -> &'static str {
            self.name
        }
        fn can_run(&self, _ctx: &ActionContext) -> bool {
            false
        }
        fn chat_while_busy(&self, _ctx: &ActionContext) -> bool {
            self.chatty
        }
        async fn run(&self, _ctx: &mut ActionContext) -> Result<()> {
            Ok(())
        }
    }

    fn registry_of_chatty(actions: Vec<Chatty>) -> ActionRegistry {
        ActionRegistry {
            entries: actions
                .into_iter()
                .map(|a| Entry {
                    timing: ActionTiming::default(),
                    action: Arc::new(a),
                    sched: Mutex::new(SchedState::default()),
                })
                .collect(),
        }
    }

    #[test]
    fn the_chat_candidate_is_an_action_that_can_talk_while_busy() {
        let r = registry_of_chatty(vec![
            Chatty { name: "mute", chatty: false },
            Chatty { name: "talker", chatty: true },
        ]);
        assert_eq!(r.chat_candidate(&dummy_ctx()).unwrap().name(), "talker");
        let none = registry_of_chatty(vec![Chatty { name: "mute", chatty: false }]);
        assert!(none.chat_candidate(&dummy_ctx()).is_none());
    }

    #[test]
    fn the_chat_candidate_still_obeys_the_schedule_gate() {
        let r = registry_of_chatty(vec![Chatty { name: "talker", chatty: true }]);
        let mut ctx = dummy_ctx();
        ctx.allowed_actions = Some(["go_home".to_string()].into_iter().collect());
        assert!(r.chat_candidate(&ctx).is_none(), "action non permise à cette heure");
        ctx.allowed_actions = Some(["talker".to_string()].into_iter().collect());
        assert!(r.chat_candidate(&ctx).is_some());
    }

    fn registry_with(action: Dummy) -> ActionRegistry {
        ActionRegistry {
            entries: vec![Entry {
                timing: action.timing(),
                action: Arc::new(action),
                sched: Mutex::new(SchedState::default()),
            }],
        }
    }

    fn dummy_ctx() -> ActionContext {
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        ActionContext {
            npc_name: "Test".into(),
            world: Arc::new(WorldView::new("self".into())),
            state: Arc::new(NpcState::new()),
            send: HorizonSender::__test_new(tx),
            rng: StdRng::seed_from_u64(0),
            allowed_actions: None,
            depot_role: crate::depot::DepotRole::Uncoordinated,
            npc_id: None,
        }
    }

    #[test]
    fn once_action_is_picked_only_before_it_has_run() {
        let reg = registry_with(Dummy {
            name: "once",
            timing: ActionTiming {
                once: true,
                ..Default::default()
            },
        });
        let ctx = dummy_ctx();
        assert!(reg.pick(&ctx).is_some());
        reg.mark_started("once");
        assert!(reg.pick(&ctx).is_none(), "once action must not be re-picked");
    }

    #[test]
    fn cooldown_blocks_until_elapsed() {
        let reg = registry_with(Dummy {
            name: "cd",
            timing: ActionTiming {
                cooldown: Some(Duration::from_secs(3600)),
                ..Default::default()
            },
        });
        let ctx = dummy_ctx();
        reg.mark_started("cd");
        reg.mark_finished("cd");
        assert!(
            reg.pick(&ctx).is_none(),
            "still within cooldown of last finish"
        );
    }

    #[test]
    fn schedule_gate_filters_out_disallowed_actions() {
        use std::collections::HashSet;
        let reg = registry_with(Dummy {
            name: "work",
            timing: ActionTiming::default(),
        });
        let mut ctx = dummy_ctx();

        // No schedule => eligible.
        assert!(reg.pick(&ctx).is_some());

        // Schedule allows a different action => filtered out.
        ctx.allowed_actions = Some(HashSet::from(["go_home".to_string()]));
        assert!(reg.pick(&ctx).is_none());

        // Schedule allows this action => eligible again.
        ctx.allowed_actions = Some(HashSet::from(["work".to_string()]));
        assert!(reg.pick(&ctx).is_some());
    }

    #[test]
    fn unrestricted_action_is_always_eligible() {
        let reg = registry_with(Dummy {
            name: "free",
            timing: ActionTiming::default(),
        });
        let ctx = dummy_ctx();
        assert!(reg.pick(&ctx).is_some());
        reg.mark_started("free");
        reg.mark_finished("free");
        assert!(reg.pick(&ctx).is_some(), "no timing => re-eligible at once");
    }
}
