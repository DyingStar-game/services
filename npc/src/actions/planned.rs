//! Comportements autonomes pilotés par le planificateur (`crate::planning`).
//!
//! Une action existante (`take_a_walk`, `going_to_work`…) reste l'*implémentation* de ses
//! compétences ; ce module ne fait que la mettre sous le contrôle d'un **but** : elle n'est
//! éligible que si le premier pas du plan qui mène au but est l'une de ses compétences.
//! Un PNJ assis dans un véhicule ne se promène donc plus : le plan commence par `Exit`, que
//! l'action ne sait pas faire, elle se tait.
//!
//! Derrière le drapeau `goap` du PNJ (`NpcSpec::goap`) : sans lui, les actions s'enregistrent
//! telles quelles et rien ne change.

use std::sync::Arc;

use async_trait::async_trait;
use tracing::debug;

use super::{vehicle_access, Action, ActionContext, ActionTiming, Layer};
use crate::{
    error::Result,
    npc::state::NpcStatus,
    planning::{self, Fact, Facts, Goal, Skill},
};

/// Une action existante, mise sous contrôle d'un but.
pub struct Planned {
    inner: Arc<dyn Action>,
    goal: Goal,
    /// Les compétences que `inner` sait exécuter.
    skills: &'static [Skill],
    /// Lit les faits du monde qui concernent ce comportement.
    observe: fn(&ActionContext) -> Facts,
}

impl Planned {
    /// La promenade : but `Strolled`, exécutée par `take_a_walk`.
    pub fn stroll(inner: Arc<dyn Action>) -> Self {
        Self { inner, goal: Goal::Strolled, skills: &[Skill::WalkToPoint, Skill::Linger], observe: observe_stroll }
    }

    /// Le trajet au travail : but `Working`, exécuté par `going_to_work`.
    /// `has_workplace` : le PNJ a un lieu de travail configuré.
    pub fn work(inner: Arc<dyn Action>, has_workplace: bool) -> Self {
        // Le lieu de travail est fixé à la création du PNJ : on l'inscrit dans le pointeur de
        // fonction via deux observateurs plutôt que de capturer.
        let observe = if has_workplace { observe_work_with_place } else { observe_work_without_place };
        Self { inner, goal: Goal::Working, skills: &[Skill::WalkToWork], observe }
    }

    /// Le pas que le plan juge à faire maintenant (`None` : pas de plan, ou but atteint).
    fn next_step(&self, ctx: &ActionContext) -> Option<Skill> {
        planning::plan((self.observe)(ctx), self.goal)?.first().copied()
    }
}

#[async_trait]
impl Action for Planned {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn layer(&self) -> Layer {
        self.inner.layer()
    }
    fn priority(&self) -> i32 {
        self.inner.priority()
    }
    fn timing(&self) -> ActionTiming {
        self.inner.timing()
    }
    fn chat_while_busy(&self, ctx: &ActionContext) -> bool {
        self.inner.chat_while_busy(ctx)
    }
    async fn run_chat(&self, ctx: &mut ActionContext) -> Result<()> {
        self.inner.run_chat(ctx).await
    }

    fn can_run(&self, ctx: &ActionContext) -> bool {
        if !self.inner.can_run(ctx) {
            return false;
        }
        let step = self.next_step(ctx);
        let ok = step.is_some_and(|s| self.skills.contains(&s));
        if !ok {
            debug!(npc = %ctx.npc_name, action = self.inner.name(), ?step, goal = ?self.goal, "plan: action not on the path to the goal");
        }
        ok
    }

    async fn run(&self, ctx: &mut ActionContext) -> Result<()> {
        self.inner.run(ctx).await
    }
}

fn aboard(ctx: &ActionContext) -> bool {
    vehicle_access::aboard(&ctx.world).is_some()
}

fn observe_stroll(ctx: &ActionContext) -> Facts {
    let status = ctx.state.status();
    Facts::default()
        .with(Fact::PositionKnown, ctx.world.my_position().is_some())
        .with(Fact::Aboard, aboard(ctx))
        // À l'arrêt au point atteint, en pause : reste `Linger`.
        .with(Fact::AtWalkPoint, status == NpcStatus::WalkPause)
        // Le travail prime : en route vers le poste ou déjà dessus, pas de promenade.
        .with(Fact::HeadingToWork, status == NpcStatus::GoingToWork)
        .with(Fact::AtWork, status == NpcStatus::AtWork)
}

fn observe_work(ctx: &ActionContext, has_workplace: bool) -> Facts {
    Facts::default()
        .with(Fact::WorkplaceKnown, has_workplace)
        .with(Fact::Aboard, aboard(ctx))
        .with(Fact::AtWork, ctx.state.status() == NpcStatus::AtWork)
}

fn observe_work_with_place(ctx: &ActionContext) -> Facts {
    observe_work(ctx, true)
}

fn observe_work_without_place(ctx: &ActionContext) -> Facts {
    observe_work(ctx, false)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rand::{rngs::StdRng, SeedableRng};
    use serde_json::json;

    use super::*;
    use crate::{
        actions::{going_to_work::GoingToWork, take_a_walk::TakeAWalk},
        horizon::{
            client::HorizonSender,
            messages::{GorcFrame, GorcKind, Vec3},
        },
        npc::{spec::PlaceWhereWork, state::NpcState},
        world::view::WorldView,
    };

    fn ctx() -> ActionContext {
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

    fn frame(ctx: &ActionContext, id: &str, kind: &str, data: serde_json::Value) {
        ctx.world.apply(&GorcFrame {
            kind: GorcKind::Update,
            channel: 0,
            object_id: id.into(),
            object_type: kind.into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data,
        });
    }

    fn stand(ctx: &ActionContext) {
        frame(ctx, "self", "player", json!({ "position": {"x": 1.0, "y": 0.0, "z": 2.0}, "parent_id": "" }));
    }

    fn place() -> PlaceWhereWork {
        PlaceWhereWork { uuid: "w".into(), planet: None, position: Vec3 { x: 1.0, y: 0.0, z: 1.0 } }
    }

    fn walk() -> Planned {
        Planned::stroll(Arc::new(TakeAWalk::new(None)))
    }

    fn work() -> Planned {
        Planned::work(Arc::new(GoingToWork::new(Some(place()))), true)
    }

    #[test]
    fn the_planned_wrapper_keeps_the_identity_of_the_action_it_wraps() {
        let (w, bare) = (walk(), TakeAWalk::new(None));
        assert_eq!((w.name(), w.layer(), w.priority()), (bare.name(), bare.layer(), bare.priority()));
    }

    #[test]
    fn a_stroll_goes_ahead_exactly_when_the_bare_action_would_on_foot() {
        let c = ctx();
        assert!(!walk().can_run(&c), "position inconnue : rien à tirer");
        stand(&c);
        assert!(walk().can_run(&c));
        // Les trois états de la boucle de promenade se comportent comme sans planificateur.
        for status in [NpcStatus::Idle, NpcStatus::Walking, NpcStatus::WalkPause] {
            c.state.set_status(status);
            assert_eq!(walk().can_run(&c), TakeAWalk::new(None).can_run(&c), "{status:?}");
        }
    }

    #[test]
    fn an_npc_seated_in_a_vehicle_does_not_stroll() {
        let c = ctx();
        stand(&c);
        // Assis : le camion réplique la table de ses sièges, avec ce PNJ au volant.
        c.world.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 6,
            object_id: "truck".into(),
            object_type: "vehicle".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({ "position": {"x": 1.0, "y": 0.0, "z": 2.0}, "parent_id": "", "seats": {"seat_driver": "self"} }),
        });
        assert!(vehicle_access::aboard(&c.world).is_some(), "précondition : le PNJ est à bord");
        assert!(TakeAWalk::new(None).can_run(&c), "sans planificateur il se promènerait");
        assert!(!walk().can_run(&c), "avec : le plan commence par `Exit`");
        assert_eq!(walk().next_step(&c), Some(Skill::Exit));
    }

    #[test]
    fn work_follows_the_bare_action_on_foot_and_stops_once_at_work() {
        let c = ctx();
        c.state.set_status(NpcStatus::AtHome);
        assert!(work().can_run(&c));
        c.state.set_status(NpcStatus::GoingToWork);
        assert!(!work().can_run(&c), "en route : cède l'emplacement");
        frame(&c, "self", "player", json!({ "npc_arrived": true }));
        assert!(work().can_run(&c), "arrivée signalée : il faut l'acquitter");
        c.state.set_status(NpcStatus::AtWork);
        assert!(!work().can_run(&c));
    }

    #[test]
    fn a_stroll_and_the_trip_to_work_never_run_back_to_back_fighting_for_the_slot() {
        let c = ctx();
        stand(&c);
        // Libre : le travail part (il prime), la promenade aussi pourrait.
        c.state.set_status(NpcStatus::AtHome);
        assert!(work().can_run(&c));
        // Le trajet est engagé : la promenade se tait, bien que l'action nue partirait.
        c.state.set_status(NpcStatus::GoingToWork);
        assert!(TakeAWalk::new(None).can_run(&c), "précondition : sans planificateur elle vole la main");
        assert!(!walk().can_run(&c));
        // À son poste : il y reste.
        c.state.set_status(NpcStatus::AtWork);
        assert!(!walk().can_run(&c));
        // En promenade, le travail peut la couper.
        c.state.set_status(NpcStatus::Walking);
        assert!(work().can_run(&c));
    }

    #[test]
    fn without_a_workplace_the_work_goal_has_no_plan() {
        let c = ctx();
        c.state.set_status(NpcStatus::AtHome);
        let w = Planned::work(Arc::new(GoingToWork::new(None)), false);
        assert_eq!(w.next_step(&c), None);
        assert!(!w.can_run(&c));
    }
}
