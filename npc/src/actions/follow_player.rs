//! `follow_player` : suit le joueur **que le PNJ a été prié de suivre**.
//!
//! Le PNJ ne suit personne de lui-même : le mode « suivre » commence quand le joueur le lui
//! demande (l'outil `follow` du harnais LLM écrit son UUID sous la clé `follow_target` du
//! blackboard) et s'arrête quand on lui dit d'arrêter. Il reste alors à ~2 m du joueur
//! désigné, sans en changer même si un autre passe plus près ; si ce joueur sort de la zone,
//! il attend qu'il revienne.
//!
//! Action scriptée, sans LLM : elle avance par petits pas (une relance par `STEP_INTERVAL`),
//! donc `llm_turn` (couche `Goal`) peut la couper pour parler et elle reprend ensuite. Les
//! autres PNJ du monde sont vus comme des joueurs (Horizon ne les distingue pas ici).

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use serde_json::{json, Value};
use tracing::debug;

use super::{Action, ActionContext, ActionTiming};
use crate::{error::Result, horizon::messages::Vec3, npc::state::NpcStatus};

/// Clé du blackboard : UUID du joueur suivi.
pub const FOLLOW_TARGET_KEY: &str = "follow_target";
/// Clé du blackboard : `true` quand on a demandé au PNJ d'arrêter de suivre
/// (réflexe d'arrêt ou outil `stop`) ; effacée par l'outil `follow`.
pub const FOLLOW_HALTED_KEY: &str = "follow_halted";
/// Distance à laquelle le PNJ s'arrête devant le joueur (m).
const KEEP_DISTANCE_M: f64 = 2.0;
/// Écart (m) à partir duquel il se remet en marche (légère hystérésis avec
/// `KEEP_DISTANCE_M` pour ne pas piétiner) : distance de conversation.
const START_DISTANCE_M: f64 = 2.6;
/// Le point visé doit avoir bougé de plus que ça pour renvoyer un ordre.
const RETARGET_M: f64 = 1.5;
/// Au plus un ordre par ce délai, même si le joueur court.
const STEP_INTERVAL: Duration = Duration::from_millis(700);

#[derive(Default)]
pub struct FollowPlayer {
    /// Dernier point ordonné (global) et quand, pour ne pas inonder le serveur.
    last_order: Mutex<Option<(Vec3, Instant)>>,
}

fn dist(a: Vec3, b: Vec3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

impl FollowPlayer {
    /// Le joueur à suivre (UUID, position globale) : celui qu'on a prié de suivre, s'il
    /// est en vue. `None` : personne à suivre (aucun ordre, ou il est parti).
    fn target(&self, ctx: &ActionContext, _here: Vec3) -> Option<(String, Vec3)> {
        // Seulement le joueur désigné par un ordre explicite : jamais « le premier venu ».
        let uuid = ctx.state.get(FOLLOW_TARGET_KEY).and_then(|v| v.as_str().map(str::to_string))?;
        let p = ctx.world.players.get(&uuid)?;
        let g = ctx.world.resolve_global(p.position, p.parent_id.as_deref())?;
        Some((uuid, g))
    }

    /// Faut-il (re)partir maintenant ? Point visé : à `KEEP_DISTANCE_M` du joueur,
    /// sur la ligne qui le relie au PNJ.
    fn plan(&self, ctx: &ActionContext) -> Option<(String, Vec3, Vec3)> {
        if ctx.state.get(FOLLOW_HALTED_KEY) == Some(json!(true)) {
            return None;
        }
        let here = ctx.world.my_global_position()?;
        let (uuid, there) = self.target(ctx, here)?;
        let d = dist(here, there);
        let moving = ctx.state.status() == NpcStatus::Following;
        if d <= if moving { KEEP_DISTANCE_M + 0.2 } else { START_DISTANCE_M } {
            return None;
        }
        let k = KEEP_DISTANCE_M / d;
        let goal = Vec3 {
            x: there.x + (here.x - there.x) * k,
            y: there.y + (here.y - there.y) * k,
            z: there.z + (here.z - there.z) * k,
        };
        if let Some((last, at)) = *self.last_order.lock().unwrap() {
            if at.elapsed() < STEP_INTERVAL || dist(last, goal) < RETARGET_M {
                return None;
            }
        }
        Some((uuid, here, goal))
    }
}

#[async_trait]
impl Action for FollowPlayer {
    fn name(&self) -> &'static str {
        "follow_player"
    }

    /// Au-dessus de la promenade (20), sous la salutation (100), `llm_turn` (101)
    /// et le planning.
    fn layer(&self) -> super::Layer {
        super::Layer::Ambient
    }

    fn priority(&self) -> i32 {
        30
    }

    fn timing(&self) -> ActionTiming {
        ActionTiming { min_interval: Some(STEP_INTERVAL), timeout: Some(Duration::from_secs(10)), ..Default::default() }
    }

    fn can_run(&self, ctx: &ActionContext) -> bool {
        self.plan(ctx).is_some()
            // Arrivé : on acquitte et on repasse au repos.
            || (ctx.state.status() == NpcStatus::Following && ctx.world.npc_arrived())
    }

    async fn run(&self, ctx: &mut ActionContext) -> Result<()> {
        let frame = ctx.world.my_parent().unwrap_or_default();
        let Some((uuid, here, goal)) = self.plan(ctx) else {
            // Rien à viser : arrivé près du joueur.
            ctx.send.send("player", "client_action", ack(&frame)).await?;
            ctx.world.clear_arrived();
            ctx.state.set_status(NpcStatus::Idle);
            return Ok(());
        };
        // Cible exprimée dans le repère du PNJ (comme `take_a_walk`).
        let Some(local) = ctx.world.my_position() else {
            return Ok(());
        };
        let order = json!({
            "x": local.x + (goal.x - here.x),
            "y": local.y + (goal.y - here.y),
            "z": local.z + (goal.z - here.z),
        });
        debug!(npc = %ctx.npc_name, player = %uuid, "je suis le joueur que j'ai promis de suivre");
        // Un `npc_arrived` périmé validerait le trajet sur-le-champ (cf. GoToPlace).
        ctx.send.send("player", "client_action", ack(&frame)).await?;
        ctx.world.clear_arrived();
        ctx.send
            .send(
                "player",
                "client_action",
                json!({ "action": "npc_go_to_position", "uuid": frame, "position": order }),
            )
            .await?;
        *self.last_order.lock().unwrap() = Some((goal, Instant::now()));
        ctx.state.set_status(NpcStatus::Following);
        Ok(())
    }
}

fn ack(frame: &str) -> Value {
    json!({ "action": "npc_arrived_ack", "uuid": frame })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rand::{rngs::StdRng, SeedableRng};

    use super::*;
    use crate::{
        horizon::{
            client::HorizonSender,
            messages::{GorcFrame, GorcKind},
        },
        npc::state::NpcState,
        world::view::WorldView,
    };

    fn at(w: &WorldView, id: &str, x: f64) {
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 0,
            object_id: id.into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({"position": {"x": x, "y": 0.0, "z": 1000.0}}),
        });
    }

    fn ctx(w: Arc<WorldView>) -> (ActionContext, tokio::sync::mpsc::Receiver<Value>) {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let c = ActionContext {
            npc_name: "Karl".into(),
            world: w,
            state: Arc::new(NpcState::new()),
            send: HorizonSender::__test_new(tx),
            rng: StdRng::seed_from_u64(0),
            allowed_actions: None,
            depot_role: crate::depot::DepotRole::Uncoordinated,
            npc_id: None,
        };
        (c, rx)
    }

    fn world() -> Arc<WorldView> {
        let w = Arc::new(WorldView::new("me".into()));
        at(&w, "me", 1000.0);
        w
    }

    fn drain(rx: &mut tokio::sync::mpsc::Receiver<Value>) -> Vec<Value> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    /// Contexte d'un PNJ prié de suivre `who`.
    fn following(w: Arc<WorldView>, who: &str) -> (ActionContext, tokio::sync::mpsc::Receiver<Value>) {
        let (c, rx) = ctx(w);
        c.state.set(FOLLOW_TARGET_KEY, json!(who));
        (c, rx)
    }

    #[test]
    fn follows_nobody_unless_asked_to() {
        // Un joueur est là, à 10 m : sans ordre explicite, le PNJ ne bouge pas.
        let w = world();
        at(&w, "p", 1010.0);
        let (c, _rx) = ctx(w);
        let a = FollowPlayer::default();
        assert!(!a.can_run(&c), "pas de « premier joueur croisé » : il faut le lui demander");
        c.state.set(FOLLOW_TARGET_KEY, json!("p"));
        assert!(a.can_run(&c), "prié de suivre p : il y va");
    }

    #[test]
    fn idle_without_a_self_position() {
        let w = Arc::new(WorldView::new("me".into()));
        at(&w, "p", 1010.0);
        let (c, _rx) = following(w, "p");
        assert!(!FollowPlayer::default().can_run(&c), "pas de position propre : on ne mesure pas depuis l'origine");
    }

    #[test]
    fn stays_put_when_the_player_is_already_close() {
        let w = world();
        at(&w, "p", 1002.4);
        let (c, _rx) = following(w, "p");
        assert!(!FollowPlayer::default().can_run(&c));
    }

    #[test]
    fn a_halted_npc_does_not_follow_until_told_to() {
        let w = world();
        at(&w, "p", 1010.0);
        let (c, _rx) = following(w, "p");
        let a = FollowPlayer::default();
        assert!(a.can_run(&c));
        c.state.set(FOLLOW_HALTED_KEY, json!(true));
        assert!(!a.can_run(&c), "arrêté : il reste là");
        c.state.remove(FOLLOW_HALTED_KEY);
        assert!(a.can_run(&c));
    }

    #[tokio::test]
    async fn walks_toward_the_chosen_player_and_stops_two_metres_short() {
        let w = world();
        at(&w, "p", 1010.0);
        let (mut c, mut rx) = following(w, "p");
        let a = FollowPlayer::default();
        assert!(a.can_run(&c));
        a.run(&mut c).await.unwrap();
        let sent = drain(&mut rx);
        assert_eq!(sent[0]["data"]["action"], "npc_arrived_ack");
        assert_eq!(sent[1]["data"]["action"], "npc_go_to_position");
        let x = sent[1]["data"]["position"]["x"].as_f64().unwrap();
        assert!((x - 1008.0).abs() < 1e-9, "à 2 m du joueur, pas sur lui : {x}");
        assert_eq!(c.state.status(), NpcStatus::Following);
    }

    #[test]
    fn keeps_following_the_chosen_player_even_if_another_is_nearer() {
        let w = world();
        at(&w, "first", 1020.0);
        at(&w, "second", 1005.0);
        let (c, _rx) = following(w, "first");
        let (uuid, _, _) = FollowPlayer::default().plan(&c).unwrap();
        assert_eq!(uuid, "first");
    }

    #[test]
    fn when_the_chosen_player_leaves_it_waits_and_never_picks_someone_else() {
        let w = world();
        at(&w, "first", 1020.0);
        let (c, _rx) = following(w.clone(), "first");
        let a = FollowPlayer::default();
        assert!(a.can_run(&c));
        w.players.remove("first");
        at(&w, "second", 1015.0);
        assert!(!a.can_run(&c), "l'autre joueur n'est pas celui qu'on lui a demandé de suivre");
        assert_eq!(c.state.get(FOLLOW_TARGET_KEY), Some(json!("first")), "l'ordre tient toujours");
        at(&w, "first", 1018.0); // il revient
        assert!(a.can_run(&c));
    }

    #[tokio::test]
    async fn does_not_flood_the_server_while_the_player_barely_moves() {
        let w = world();
        at(&w, "p", 1010.0);
        let (mut c, _rx) = following(w.clone(), "p");
        let a = FollowPlayer::default();
        a.run(&mut c).await.unwrap();
        assert!(!a.can_run(&c), "même cible, trop tôt");
    }

    #[tokio::test]
    async fn acknowledges_arrival_and_goes_idle() {
        let w = world();
        at(&w, "p", 1010.0);
        let (mut c, mut rx) = following(w.clone(), "p");
        let a = FollowPlayer::default();
        a.run(&mut c).await.unwrap();
        drain(&mut rx);
        // Le joueur est venu à portée et le serveur signale l'arrivée.
        at(&w, "p", 1002.0);
        w.apply(&GorcFrame {
            kind: GorcKind::UpdateProperty,
            channel: 0,
            object_id: "me".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({"npc_arrived": true}),
        });
        assert!(a.can_run(&c));
        a.run(&mut c).await.unwrap();
        assert_eq!(drain(&mut rx)[0]["data"]["action"], "npc_arrived_ack");
        assert_eq!(c.state.status(), NpcStatus::Idle);
    }
}
