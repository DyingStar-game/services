pub mod context;
pub mod registry;
pub mod timing;
pub mod trip;

pub mod depot_common;
pub mod depot_reception_coordinator;
pub mod depot_store_item;
pub mod depot_store_reception_to_temp_area;
pub mod detect_player_and_greet;
pub mod dialogue_turn;
pub mod drive_to_factory;
pub mod driving;
pub mod follow_player;
pub mod go_to_place;
pub mod go_to_point;
pub mod going_to_work;
pub mod llm_turn;
pub mod manual;
pub mod planned;
pub mod reception_players;
pub mod take_a_walk;
pub mod vehicle_access;

// stubs — compile, registered, but `can_run` returns false
pub mod check_vehicle_components;
pub mod go_sell_object;

pub mod conversations;

use async_trait::async_trait;

use crate::error::Result;
pub use context::ActionContext;
pub use registry::ActionRegistry;
pub use timing::ActionTiming;

/// Arbitration layers, highest first in effect. This is the root of the decision
/// tree that the numeric priorities used to encode implicitly:
/// an explicit goal (what a player asked for, what the LLM decided) outranks the
/// schedule's routine, which outranks ambient behaviour (strolling, following).
/// Safety reflexes ("stop") sit above all of it, inside the actions that own a
/// long-running body (see `llm_turn`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Idle filler: wandering, tagging along.
    Ambient,
    /// The schedule's activities and standing duties (work, meals, depot, trips).
    Routine,
    /// An explicit goal set by a player or the LLM.
    Goal,
}

/// Anything an NPC can decide to do. Implementations live in one file per
/// behavior under `src/actions/`. The scheduler polls `can_run` on every tick
/// and `await`s `run` for the chosen action.
#[async_trait]
pub trait Action: Send + Sync {
    /// Unique short identifier — matches entries in `NpcSpec.action_profile`.
    fn name(&self) -> &'static str;

    /// Which arbitration layer the action belongs to. A higher layer always beats a
    /// lower one, whatever their numeric priorities; `priority` only ranks actions
    /// *within* a layer. Default [`Layer::Routine`], so existing actions keep the
    /// ordering they had.
    fn layer(&self) -> Layer {
        Layer::Routine
    }

    /// Higher priority wins when multiple actions are eligible within a layer.
    /// Default 0.
    fn priority(&self) -> i32 {
        0
    }

    /// Peut-elle répondre à un joueur **pendant qu'une autre action tient l'emplacement**
    /// (tâche d'administration, trajet scripté…) ? Prédicat bon marché, sans réseau. Par
    /// défaut non. Voir [`Action::run_chat`].
    fn chat_while_busy(&self, _ctx: &ActionContext) -> bool {
        false
    }

    /// Répond *de vive voix seulement*, en parallèle de l'action en cours : sans bouger,
    /// sans l'interrompre, sans changer l'état du PNJ. Lancé par le planificateur quand
    /// `chat_while_busy` est vrai.
    async fn run_chat(&self, _ctx: &mut ActionContext) -> Result<()> {
        Ok(())
    }

    /// Declarative cadence and run timeout. The scheduler enforces this on top
    /// of `can_run`; default is unrestricted. See [`ActionTiming`].
    fn timing(&self) -> ActionTiming {
        ActionTiming::default()
    }

    /// Cheap synchronous predicate: may this action start right now?
    fn can_run(&self, ctx: &ActionContext) -> bool;

    /// Execute the action. Should `await` Horizon I/O and may run for any
    /// duration. The scheduler will not start a new action until this returns.
    async fn run(&self, ctx: &mut ActionContext) -> Result<()>;
}
