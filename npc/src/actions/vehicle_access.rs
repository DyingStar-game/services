//! Monter dans un véhicule et en descendre, pour les PNJ pilotés par le LLM
//! (outils `enter_vehicle` / `exit_vehicle`).
//!
//! Ne conduit pas : le PNJ prend une place et la quitte. Il réutilise les
//! requêtes de `drive_to_factory` (`vehicle_door`, `enter_vehicle`,
//! `exit_vehicle`), que le serveur de jeu valide comme pour un joueur (portée,
//! ligne de vue, portière ouverte), et la confirmation par l'état répliqué
//! (propriété `seats`, repère parent du PNJ) : sans confirmation, c'est un échec.

use std::time::Duration;

use serde_json::Value;
use tokio::time;
use tracing::{info, warn};

use super::{
    ActionContext,
    drive_to_factory::{CONFIRM_WAIT, REQUEST_ATTEMPTS, board, send, set_control, set_door},
};
use crate::{error::Result, scene_layouts::{SceneLayouts, normalize}, world::{state::ObjectState, view::WorldView}};

/// Au-delà, le PNJ s'approche d'abord : le serveur refuse de faire monter de plus
/// loin (la montée qui marche se fait à ~2 m ; le point d'approche de la
/// portière du camion est à 1,9 m de son centre).
pub const ENTER_RANGE_M: f64 = 2.5;

/// Comment monter dans un véhicule donné.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardingPlan {
    /// Clé de siège attendue par `enter_vehicle` (ex. `seat_driver`).
    pub seat: String,
    /// Portière à ouvrir avant de monter (plan de scène), si on la connaît.
    pub door: Option<String>,
}

/// Le véhicule dans lequel le PNJ se trouve (son repère parent est un `vehicle`).
pub fn aboard(world: &WorldView) -> Option<String> {
    // Assis, le serveur laisse `parent_id` à l'ancien repère : la table des
    // sièges du véhicule fait foi.
    if let Some(v) = world.seated_vehicle() {
        return Some(v);
    }
    let parent = world.my_parent().filter(|p| !p.is_empty())?;
    let o = world.objects.get(&parent)?;
    (o.object_type == "vehicle").then_some(parent)
}

/// Le véhicule dont le PNJ occupe le siège conducteur (clé de siège contenant
/// `driver`), d'après la table `seats` répliquée.
pub fn driving_seat_of(world: &WorldView) -> Option<String> {
    let v = world.seated_vehicle()?;
    let o = world.objects.get(&v)?;
    let mine = o
        .property("seats")?
        .as_object()?
        .iter()
        .any(|(seat, who)| seat.contains("driver") && who.as_str() == Some(world.my_uuid.as_str()));
    mine.then_some(v)
}

/// Moteur du véhicule où le PNJ est conducteur : `Some(allumé)`, sinon `None`.
pub fn engine_on(world: &WorldView) -> Option<bool> {
    let v = driving_seat_of(world)?;
    let o = world.objects.get(&v)?;
    Some(super::driving::VehicleState::read(&o).engine)
}

/// Allume (`true`) ou coupe (`false`) le moteur du véhicule que le PNJ conduit.
/// `true` quand l'état répliqué confirme.
pub async fn set_engine(ctx: &ActionContext, on: bool) -> Result<bool> {
    let Some(vehicle) = driving_seat_of(&ctx.world) else {
        return Ok(false);
    };
    let done = set_control(ctx, &vehicle, "vehicle_ignition", on, |s| s.engine).await?;
    info!(npc = %ctx.npc_name, %vehicle, on, done, "contact");
    Ok(done)
}

/// Place et portière à utiliser. D'abord le plan de scène exporté de Godot
/// (siège conducteur + sa portière), sinon la première place libre annoncée par
/// le véhicule dans `seats` (sans portière connue : on tente quand même).
pub fn boarding_plan(o: &ObjectState) -> Option<BoardingPlan> {
    let layout = o
        .property("scenename")
        .and_then(Value::as_str)
        .and_then(|s| SceneLayouts::shared().get(normalize(s)).cloned());
    if let Some(seat) = layout.as_ref().and_then(|l| l.driver_seat().cloned()) {
        let free = o
            .property("seats")
            .and_then(|s| s.get(&seat.key))
            .and_then(Value::as_str)
            .is_none_or(str::is_empty);
        if free {
            return Some(BoardingPlan { seat: seat.key, door: (!seat.door_id.is_empty()).then_some(seat.door_id) });
        }
    }
    let seats = o.property("seats")?.as_object()?;
    seats
        .iter()
        .find(|(_, who)| who.as_str().is_some_and(str::is_empty))
        .map(|(k, _)| BoardingPlan { seat: k.clone(), door: None })
}

/// Monte dans `vehicle` (à portée). `true` quand le serveur a assis le PNJ.
pub async fn enter(ctx: &ActionContext, vehicle: &str) -> Result<bool> {
    let Some(plan) = ctx.world.objects.get(vehicle).and_then(|o| boarding_plan(&o)) else {
        warn!(npc = %ctx.npc_name, %vehicle, "aucune place libre connue dans ce véhicule");
        return Ok(false);
    };
    if let Some(door) = &plan.door {
        // Si elle ne s'ouvre pas, on tente quand même : la porte peut déjà l'être.
        if !set_door(ctx, vehicle, door, true, "outdoor").await? {
            warn!(npc = %ctx.npc_name, %vehicle, %door, "la portière ne s'ouvre pas");
        }
    }
    let seated = board(ctx, vehicle, &plan.seat).await?;
    info!(npc = %ctx.npc_name, %vehicle, seat = %plan.seat, seated, "montée dans le véhicule");
    if seated {
        // Comme `drive_to_factory` : on referme derrière soi avant de rouler.
        if let Some(door) = &plan.door {
            let _ = set_door(ctx, vehicle, door, false, "indoor").await?;
        }
    }
    Ok(seated)
}

/// Descend de `vehicle`. `true` quand le PNJ n'y est plus.
pub async fn exit(ctx: &ActionContext, vehicle: &str) -> Result<bool> {
    let door = ctx
        .world
        .objects
        .get(vehicle)
        .and_then(|o| boarding_plan(&o).or_else(|| layout_door(&o)))
        .and_then(|p| p.door);
    if let Some(door) = door {
        // Le serveur refuse de laisser sortir un joueur assis derrière une porte fermée.
        let _ = set_door(ctx, vehicle, &door, true, "indoor").await?;
    }
    let out = |ctx: &ActionContext| {
        ctx.world.seated_vehicle().as_deref() != Some(vehicle) && ctx.world.my_parent().as_deref() != Some(vehicle)
    };
    for _ in 0..REQUEST_ATTEMPTS {
        send(ctx, serde_json::json!({"action": "exit_vehicle", "target_uuid": vehicle})).await?;
        let deadline = tokio::time::Instant::now() + CONFIRM_WAIT;
        while tokio::time::Instant::now() < deadline {
            if out(ctx) {
                return Ok(true);
            }
            time::sleep(Duration::from_millis(150)).await;
        }
    }
    Ok(out(ctx))
}

/// Portière du siège conducteur d'après le plan de scène, même si la place est prise.
fn layout_door(o: &ObjectState) -> Option<BoardingPlan> {
    let layout = o
        .property("scenename")
        .and_then(Value::as_str)
        .and_then(|s| SceneLayouts::shared().get(normalize(s)).cloned())?;
    let seat = layout.driver_seat()?.clone();
    Some(BoardingPlan { door: (!seat.door_id.is_empty()).then_some(seat.door_id), seat: seat.key })
}
