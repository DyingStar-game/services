//! Vehicle skills: long acts the gateway carries out itself, because driving
//! is a fast control loop and boarding a dialogue with the game server. The
//! client asks, may cancel, and is told how it ended.

use std::sync::Arc;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time,
};
use tracing::warn;

use crate::{
    actions::{
        ActionContext,
        drive_to_factory::{DriveEnd, brake_truck, drive_truck_to},
        vehicle_access::{self, Seat, SeatPref},
    },
    error::{NpcError, Result},
    world::view::WorldView,
};

/// The longest a skill may hold the NPC.
pub const MAX_SKILL: time::Duration = time::Duration::from_secs(45 * 60);
/// The game server decides who may board; this only bounds what is tried.
const BOARD_M: f64 = 10.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "skill", rename_all = "snake_case", deny_unknown_fields)]
pub enum Skill {
    Enter { vehicle: String, passenger: bool },
    Exit,
    Engine { on: bool },
    Drive { village: String },
    Brake,
}

impl Skill {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Enter { .. } => "enter_vehicle",
            Self::Exit => "exit_vehicle",
            Self::Engine { .. } => "engine",
            Self::Drive { .. } => "drive",
            Self::Brake => "brake",
        }
    }

    pub fn check(&self, world: &WorldView) -> std::result::Result<(), &'static str> {
        match self {
            Self::Enter { vehicle, .. } => {
                let near = world.objects.get(vehicle).filter(|o| o.object_type == "vehicle").and_then(|o| {
                    let v = world.resolve_global(o.position, o.parent_id.as_deref())?;
                    let me = world.my_global_position()?;
                    let d2 = (v.x - me.x).powi(2) + (v.y - me.y).powi(2) + (v.z - me.z).powi(2);
                    Some(d2 <= BOARD_M * BOARD_M)
                });
                match near {
                    Some(true) if vehicle_access::aboard(world).is_none() => Ok(()),
                    Some(true) => Err("already aboard"),
                    _ => Err("vehicle out of reach"),
                }
            }
            Self::Exit => vehicle_access::aboard(world).map(|_| ()).ok_or("not aboard"),
            Self::Engine { .. } | Self::Drive { .. } | Self::Brake => {
                vehicle_access::driving_seat_of(world).map(|_| ()).ok_or("not at the wheel")
            }
        }
    }

    async fn run(self, ctx: &mut ActionContext) -> Result<Value> {
        Ok(match self {
            Self::Enter { vehicle, passenger } => {
                let pref = if passenger { SeatPref::Passenger } else { SeatPref::Driver };
                serde_json::to_value(vehicle_access::enter(ctx, &vehicle, pref).await?)?
            }
            Self::Exit => match vehicle_access::aboard(&ctx.world) {
                Some(v) => vehicle_access::exit(ctx, &v).await?.into(),
                None => true.into(),
            },
            Self::Engine { on } => vehicle_access::set_engine(ctx, on).await?.into(),
            Self::Drive { village } => match vehicle_access::driving_seat_of(&ctx.world) {
                Some(v) => serde_json::to_value(drive_truck_to(ctx, &v, &village).await?)?,
                None => serde_json::to_value(DriveEnd::Failed("tu n'es pas au volant".into()))?,
            },
            Self::Brake => {
                if let Some(v) = vehicle_access::driving_seat_of(&ctx.world) {
                    brake_truck(ctx, &v).await?;
                }
                Value::Null
            }
        })
    }
}

/// How a skill ended; `None`: it failed.
pub type Ended = (u64, Option<Value>);

/// A skill under way. Dropping it stops it, and a vehicle being driven is
/// braked: whatever cuts a drive (cancel, moderation, a client gone) must not
/// leave a truck rolling.
pub struct Running {
    pub act_id: u64,
    pub name: &'static str,
    handle: JoinHandle<()>,
    brake: Option<ActionContext>,
}

impl Running {
    /// `ctx` runs the skill once `after` is over; `spare` is kept to brake.
    pub fn start(act_id: u64, skill: Skill, mut ctx: ActionContext, spare: ActionContext, after: Option<JoinHandle<()>>, done: mpsc::Sender<Ended>) -> Self {
        let name = skill.name();
        let drives = matches!(skill, Skill::Drive { .. });
        let handle = tokio::spawn(async move {
            if let Some(braking) = after {
                let _ = braking.await;
            }
            let out = match time::timeout(MAX_SKILL, skill.run(&mut ctx)).await {
                Ok(Ok(v)) => Some(v),
                Ok(Err(e)) => {
                    warn!(skill = name, error = %e, "skill failed");
                    None
                }
                Err(_) => {
                    if let Some(v) = vehicle_access::driving_seat_of(&ctx.world) {
                        let _ = brake_truck(&ctx, &v).await;
                    }
                    None
                }
            };
            let _ = done.send((act_id, out)).await;
        });
        Self { act_id, name, handle, brake: drives.then_some(spare) }
    }
}

impl Running {
    /// Stop it now; the braking under way, if any. The hand brake is a toggle:
    /// whatever touches the vehicle next must wait for it.
    pub fn cut(&mut self) -> Option<JoinHandle<()>> {
        let finished = self.handle.is_finished();
        self.handle.abort();
        let ctx = self.brake.take().filter(|_| !finished)?;
        // Only moving on its own accord if still at the wheel.
        let v = vehicle_access::driving_seat_of(&ctx.world)?;
        Some(tokio::spawn(async move {
            if let Err(e) = brake_truck(&ctx, &v).await {
                warn!(error = %e, "cannot brake after an interrupted drive");
            }
        }))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.cut();
    }
}

/// Client side: where the actions hand a skill over instead of doing it.
pub struct Call {
    pub skill: Skill,
    /// Closed when the caller gave up: the skill is cancelled.
    pub done: oneshot::Sender<Option<Value>>,
}

pub struct Desk {
    tx: mpsc::Sender<Call>,
    asks: Option<mpsc::Sender<Ask>>,
}

/// Client side: a call to one of the game's services, as the NPC.
pub struct Ask {
    pub call: super::services::ServiceCall,
    /// `(status, body)`, or why it could not be made.
    pub done: oneshot::Sender<std::result::Result<(u16, Value), String>>,
}

impl Desk {
    pub fn new() -> (Arc<Self>, mpsc::Receiver<Call>) {
        let (tx, rx) = mpsc::channel(8);
        (Arc::new(Self { tx, asks: None }), rx)
    }

    /// A desk that also reaches the game's services (`gateway::services`).
    pub fn with_services() -> (Arc<Self>, mpsc::Receiver<Call>, mpsc::Receiver<Ask>) {
        let (tx, rx) = mpsc::channel(8);
        let (asks, asks_rx) = mpsc::channel(16);
        (Arc::new(Self { tx, asks: Some(asks) }), rx, asks_rx)
    }

    /// Call a game service as the NPC.
    pub async fn ask(&self, call: super::services::ServiceCall) -> std::result::Result<(u16, Value), String> {
        let asks = self.asks.as_ref().ok_or("no services here")?;
        let (done, rx) = oneshot::channel();
        asks.send(Ask { call, done }).await.map_err(|_| "gateway gone".to_string())?;
        rx.await.unwrap_or_else(|_| Err("gateway gone".into()))
    }

    /// `None`: refused, failed, or out of game.
    async fn call<T: DeserializeOwned>(&self, skill: Skill) -> Result<Option<T>> {
        let (done, rx) = oneshot::channel();
        let gone = || NpcError::WebSocket("gateway gone".into());
        self.tx.send(Call { skill, done }).await.map_err(|_| gone())?;
        match rx.await.ok().flatten() {
            Some(v) => Ok(Some(serde_json::from_value(v)?)),
            None => Ok(None),
        }
    }

    pub async fn enter(&self, vehicle: &str, pref: SeatPref) -> Result<Option<Seat>> {
        let skill = Skill::Enter { vehicle: vehicle.into(), passenger: pref == SeatPref::Passenger };
        Ok(self.call::<Option<Seat>>(skill).await?.flatten())
    }

    pub async fn exit(&self) -> Result<bool> {
        Ok(self.call(Skill::Exit).await?.unwrap_or(false))
    }

    pub async fn engine(&self, on: bool) -> Result<bool> {
        Ok(self.call(Skill::Engine { on }).await?.unwrap_or(false))
    }

    pub async fn drive(&self, village: &str) -> Result<DriveEnd> {
        let end = self.call(Skill::Drive { village: village.into() }).await?;
        Ok(end.unwrap_or_else(|| DriveEnd::Failed("tu n'as pas pu conduire".into())))
    }

    pub async fn brake(&self) -> Result<()> {
        self.call::<Value>(Skill::Brake).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use rand::{SeedableRng, rngs::StdRng};
    use serde_json::json;

    use super::*;
    use crate::{horizon::client::HorizonSender, npc::state::NpcState, world::state::ObjectState};

    fn world(seats: Value) -> Arc<WorldView> {
        let w = WorldView::new("me".into());
        let mut o = ObjectState::new("truck".into(), "vehicle".into());
        o.props.insert("seats".into(), seats);
        w.objects.insert("truck".into(), o);
        w.apply(&crate::horizon::messages::GorcFrame {
            kind: crate::horizon::messages::GorcKind::UpdateProperty,
            channel: 0,
            object_id: "me".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({ "position": {"x": 2.0, "y": 0.0, "z": 0.0} }),
        });
        Arc::new(w)
    }

    fn ctx(world: &Arc<WorldView>) -> (ActionContext, mpsc::Receiver<Value>) {
        let (tx, rx) = mpsc::channel(32);
        let c = ActionContext {
            npc_name: "T".into(),
            world: Arc::clone(world),
            state: Arc::new(NpcState::new()),
            send: HorizonSender::__test_new(tx),
            rng: StdRng::seed_from_u64(0),
            allowed_actions: None,
            depot_role: crate::depot::DepotRole::Uncoordinated,
            npc_id: None,
        };
        (c, rx)
    }

    #[test]
    fn skills_need_their_vehicle() {
        let on_foot = world(json!({"seat_driver": ""}));
        let enter = |v: &str| Skill::Enter { vehicle: v.into(), passenger: false };
        assert!(enter("truck").check(&on_foot).is_ok());
        assert!(enter("ghost").check(&on_foot).is_err());
        assert!(Skill::Exit.check(&on_foot).is_err());
        assert!(Skill::Drive { village: "F1".into() }.check(&on_foot).is_err());
        let passenger = world(json!({"seat_driver": "bob", "seat_passenger": "me"}));
        assert!(Skill::Exit.check(&passenger).is_ok());
        assert!(Skill::Engine { on: true }.check(&passenger).is_err(), "not at the wheel");
        assert!(enter("truck").check(&passenger).is_err(), "already aboard");
        let driver = world(json!({"seat_driver": "me"}));
        assert!(Skill::Drive { village: "F1".into() }.check(&driver).is_ok());
    }

    #[tokio::test]
    async fn dropping_a_drive_brakes_the_vehicle() {
        let w = world(json!({"seat_driver": "me"}));
        let (spare, mut rx) = ctx(&w);
        drop(Running {
            act_id: 1,
            name: "drive",
            handle: tokio::spawn(std::future::pending()),
            brake: Some(spare),
        });
        let m = time::timeout(time::Duration::from_secs(2), rx.recv()).await.unwrap().unwrap();
        assert_eq!(m["data"]["action"], "vehicle_input");
    }

    #[tokio::test]
    async fn the_actions_hand_their_vehicle_work_to_the_desk_and_dropping_one_cancels_it() {
        let w = world(json!({"seat_driver": "me"}));
        let (mut c, mut raw) = ctx(&w);
        let (desk, mut calls) = Desk::new();
        c.send = c.send.clone().with_desk(desk);
        let t = tokio::spawn(async move {
            let on = vehicle_access::set_engine(&c, true).await.unwrap();
            let end = drive_truck_to(&mut c, "truck", "F0003").await.unwrap();
            (on, end, c)
        });
        let k = calls.recv().await.unwrap();
        assert_eq!(k.skill, Skill::Engine { on: true });
        k.done.send(Some(json!(true))).unwrap();
        let k = calls.recv().await.unwrap();
        assert_eq!(k.skill, Skill::Drive { village: "F0003".into() });
        k.done.send(Some(serde_json::to_value(DriveEnd::Failed("route".into())).unwrap())).unwrap();
        let (on, end, c) = t.await.unwrap();
        assert!(on);
        assert_eq!(end, DriveEnd::Failed("route".into()));
        let t = tokio::spawn(async move { vehicle_access::exit(&c, "truck").await });
        let mut k = calls.recv().await.unwrap();
        t.abort();
        k.done.closed().await;
        assert!(raw.try_recv().is_err(), "no raw message");
    }
}
