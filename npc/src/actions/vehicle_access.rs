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
    if let Some(desk) = ctx.send.desk() {
        return desk.engine(on).await;
    }
    let Some(vehicle) = driving_seat_of(&ctx.world) else {
        return Ok(false);
    };
    let done = set_control(ctx, &vehicle, "vehicle_ignition", on, |s| s.engine).await?;
    info!(npc = %ctx.npc_name, %vehicle, on, done, "contact");
    Ok(done)
}

/// La place qu'on veut prendre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeatPref {
    /// Le volant d'abord, sinon une autre place libre.
    Driver,
    /// Une place passager d'abord (jamais le volant tant qu'une autre est libre).
    Passenger,
}

/// Une place libre d'un véhicule.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seat {
    /// Clé attendue par `enter_vehicle` (`seat_driver`, `seat_passenger`…).
    pub key: String,
    /// Portière à ouvrir pour y monter (plan de scène), si on la connaît.
    pub door: Option<String>,
    pub driver: bool,
}

fn layout_of(o: &ObjectState) -> Option<crate::scene_layouts::SceneLayout> {
    o.property("scenename")
        .and_then(Value::as_str)
        .and_then(|s| SceneLayouts::shared().get(normalize(s)).cloned())
}

fn occupant<'a>(o: &'a ObjectState, seat: &str) -> Option<&'a str> {
    o.property("seats")?.get(seat)?.as_str().filter(|w| !w.is_empty())
}

/// Les places **libres** de `o`, dans l'ordre où l'on veut les tenter selon `pref`.
/// D'après le plan de scène exporté de Godot (siège → portière), sinon d'après la table
/// `seats` répliquée par le véhicule (sans portière connue : on tente quand même).
pub fn candidate_seats(o: &ObjectState, pref: SeatPref) -> Vec<Seat> {
    let mut seats: Vec<Seat> = match layout_of(o) {
        Some(l) => l
            .seats
            .iter()
            .map(|s| Seat { key: s.key.clone(), door: (!s.door_id.is_empty()).then(|| s.door_id.clone()), driver: s.driver })
            .collect(),
        None => o
            .property("seats")
            .and_then(Value::as_object)
            .map(|m| m.keys().map(|k| Seat { key: k.clone(), door: None, driver: k.contains("driver") }).collect())
            .unwrap_or_default(),
    };
    seats.retain(|s| occupant(o, &s.key).is_none());
    // Tri stable : on garde l'ordre du plan de scène à l'intérieur de chaque groupe.
    seats.sort_by_key(|s| match pref {
        SeatPref::Driver => !s.driver,
        SeatPref::Passenger => s.driver,
    });
    seats
}

/// Comment monter dans un véhicule donné (première place candidate, volant de préférence).
pub fn boarding_plan(o: &ObjectState) -> Option<BoardingPlan> {
    candidate_seats(o, SeatPref::Driver).into_iter().next().map(|s| BoardingPlan { seat: s.key, door: s.door })
}

/// Monte dans `vehicle` (à portée), à la place voulue : on tente les places libres dans
/// l'ordre de préférence — si quelqu'un (un autre PNJ qui montait en même temps) a pris la
/// place entre-temps, on passe à la suivante. `Some(place)` quand le serveur a assis le PNJ.
pub async fn enter(ctx: &ActionContext, vehicle: &str, pref: SeatPref) -> Result<Option<Seat>> {
    if let Some(desk) = ctx.send.desk() {
        return desk.enter(vehicle, pref).await;
    }
    let mut tried: Vec<String> = Vec::new();
    loop {
        // Relu à chaque tentative : l'état du véhicule a pu changer.
        let Some(seat) = ctx
            .world
            .objects
            .get(vehicle)
            .and_then(|o| candidate_seats(&o, pref).into_iter().find(|s| !tried.contains(&s.key)))
        else {
            warn!(npc = %ctx.npc_name, %vehicle, "aucune place libre dans ce véhicule");
            return Ok(None);
        };
        tried.push(seat.key.clone());
        if let Some(door) = &seat.door {
            // Si elle ne s'ouvre pas, on tente quand même : la porte peut déjà l'être.
            if !set_door(ctx, vehicle, door, true, "outdoor").await? {
                warn!(npc = %ctx.npc_name, %vehicle, %door, "la portière ne s'ouvre pas");
            }
        }
        let seated = board(ctx, vehicle, &seat.key).await?;
        info!(npc = %ctx.npc_name, %vehicle, seat = %seat.key, seated, "montée dans le véhicule");
        if seated {
            // Comme `drive_to_factory` : on referme derrière soi avant de rouler.
            if let Some(door) = &seat.door {
                let _ = set_door(ctx, vehicle, door, false, "indoor").await?;
            }
            return Ok(Some(seat));
        }
    }
}

/// Descend de `vehicle`. `true` quand le PNJ n'y est plus.
pub async fn exit(ctx: &ActionContext, vehicle: &str) -> Result<bool> {
    if let Some(desk) = ctx.send.desk() {
        return desk.exit().await;
    }
    let door = ctx.world.objects.get(vehicle).and_then(|o| my_seat_door(&o, &ctx.world.my_uuid));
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

/// Portière de la place que `me` occupe (plan de scène), sinon celle du siège conducteur.
fn my_seat_door(o: &ObjectState, me: &str) -> Option<String> {
    let layout = layout_of(o)?;
    let mine = layout
        .seats
        .iter()
        .find(|s| occupant(o, &s.key) == Some(me))
        .or_else(|| layout.driver_seat())?;
    (!mine.door_id.is_empty()).then(|| mine.door_id.clone())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::horizon::messages::{GorcFrame, GorcKind};

    const TRUCK_SCENE: &str = "res://scenes/_universe/vehicles/ground/trucks/truck.tscn";

    fn truck(seats: serde_json::Value) -> WorldView {
        let w = WorldView::new("me".into());
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 6,
            object_id: "truck".into(),
            object_type: "vehicle".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({"position": {"x": 0.0, "y": 0.0, "z": 0.0}, "scenename": TRUCK_SCENE, "seats": seats}),
        });
        w
    }

    fn keys(w: &WorldView, pref: SeatPref) -> Vec<(String, Option<String>)> {
        candidate_seats(&w.objects.get("truck").unwrap(), pref).into_iter().map(|s| (s.key, s.door)).collect()
    }

    #[test]
    fn the_real_truck_has_a_driver_seat_and_a_passenger_seat_each_with_its_own_door() {
        let w = truck(json!({"seat_driver": "", "seat_passenger": ""}));
        let d = Some("front_l_door".to_string());
        let p = Some("front_r_door".to_string());
        assert_eq!(keys(&w, SeatPref::Driver), [("seat_driver".into(), d.clone()), ("seat_passenger".into(), p.clone())]);
        assert_eq!(keys(&w, SeatPref::Passenger), [("seat_passenger".into(), p), ("seat_driver".into(), d)]);
    }

    #[test]
    fn an_occupied_seat_is_never_offered_so_a_second_npc_ends_up_a_passenger() {
        // Karl vient de s'asseoir au volant : Mira, qui voulait aussi le volant, prend l'autre place.
        let w = truck(json!({"seat_driver": "karl", "seat_passenger": ""}));
        assert_eq!(keys(&w, SeatPref::Driver), [("seat_passenger".into(), Some("front_r_door".into()))]);
        assert_eq!(keys(&w, SeatPref::Passenger), [("seat_passenger".into(), Some("front_r_door".into()))]);
        let full = truck(json!({"seat_driver": "karl", "seat_passenger": "mira"}));
        assert!(keys(&full, SeatPref::Driver).is_empty(), "plus de place : on ne tente rien");
    }

    #[test]
    fn without_a_scene_layout_the_replicated_seat_table_is_used() {
        let w = WorldView::new("me".into());
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 6,
            object_id: "truck".into(),
            object_type: "vehicle".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({"seats": {"seat_passenger": "", "seat_driver": ""}}),
        });
        let k = keys(&w, SeatPref::Driver);
        assert_eq!(k.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["seat_driver", "seat_passenger"]);
        assert!(k.iter().all(|(_, door)| door.is_none()), "pas de portière connue sans plan de scène");
    }

    #[test]
    fn leaving_uses_the_door_of_the_seat_one_actually_sits_in() {
        let w = truck(json!({"seat_driver": "karl", "seat_passenger": "me"}));
        let o = w.objects.get("truck").unwrap();
        assert_eq!(my_seat_door(&o, "me").as_deref(), Some("front_r_door"), "côté passager");
        assert_eq!(my_seat_door(&o, "karl").as_deref(), Some("front_l_door"), "côté conducteur");
    }
}

