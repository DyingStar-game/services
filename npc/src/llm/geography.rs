//! Orientation du PNJ (lot 8 bis) : la carte du jeu (`config/world`, 140 lieux
//! de `tarsis_3`) et les repères en vue (garage, dépôts, mine, village).
//!
//! Sans elle, le modèle ne connaît que ses lieux de roster (souvent seulement
//! `maison`) et y retourne dès qu'on lui demande d'aller quelque part. Ici il a
//! de vrais lieux, avec distance et direction, et sait où il se trouve.
//!
//! Toutes les positions sont dans le repère de la planète (celui de la carte) ;
//! l'ordre de déplacement vise donc l'objet `planet` ancêtre du PNJ.

use crate::{
    actions::driving::{my_planet_position, object_planet_position},
    horizon::messages::Vec3,
    world::view::WorldView,
    world_data::{WorldData, geo, poi::VillageKind},
};

use super::perception::Place;

/// Lieux de la carte proposés comme destination : à pied, pas plus loin.
pub const MAP_RANGE_M: f64 = 4_000.0;
/// Au plus ce nombre de lieux de la carte (les plus proches).
const MAP_PLACES: usize = 3;
/// Repères en vue (garage, dépôt…) proposés dans ce rayon.
pub const LANDMARK_RANGE_M: f64 = 1_500.0;
/// Le PNJ s'arrête à cette distance d'un repère (un bâtiment : pas dedans).
const STAND_OFF_M: f64 = 4.0;

/// `(object_type, identifiant, description)`. `vehicle_lift` : les ponts
/// élévateurs d'un garage, là où l'on trouve (et répare) les véhicules.
const LANDMARKS: [(&str, &str, &str); 5] = [
    ("vehicle_lift", "garage", "un garage (ponts élévateurs) : c'est là qu'on trouve des véhicules"),
    ("cargo_depot", "depot", "le dépôt de marchandises"),
    ("mining_depot", "depot_minier", "le dépôt minier"),
    ("mine", "mine", "la mine"),
    ("poi_village", "village", "le centre du village"),
];

/// Bâtiments en vue proposés dans ce rayon, au plus ce nombre (les plus proches).
pub const BUILDING_RANGE_M: f64 = 500.0;
const BUILDING_PLACES: usize = 6;

/// `(fragment de la scène, identifiant, nom)` : les bâtiments où un PNJ a une
/// raison d'aller. Les autres structures (conteneurs, éoliennes…) ne sont pas des
/// destinations.
const BUILDINGS: [(&str, &str, &str); 22] = [
    ("/civic/town_hall.", "mairie", "la mairie"),
    ("/commerce/canteen.", "cantine", "la cantine"),
    ("/commerce/bar.", "bar", "le bar"),
    ("/commerce/retail_shop.", "boutique", "la boutique"),
    ("/civic/infirmary.", "infirmerie", "l'infirmerie"),
    ("/civic/school.", "ecole", "l'école"),
    ("/civic/cemetery.", "cimetiere", "le cimetière"),
    ("/civic/security_fire_station.", "caserne", "la caserne (sécurité et pompiers)"),
    ("/civic/guard_post.", "poste_de_garde", "le poste de garde"),
    ("/civic/municipal_services.", "services_municipaux", "les services municipaux"),
    ("/civic/geology_department.", "geologie", "le service de géologie"),
    ("/civic/server_room.", "salle_serveurs", "la salle des serveurs"),
    ("/houses/dormitory.", "dortoir", "le dortoir"),
    ("/houses/worker_houses.", "logements", "les logements ouvriers"),
    ("/buildings/spawn_building.", "immeuble", "l'immeuble d'habitation"),
    ("/teleporter/teleporter.", "teleporteur", "le téléporteur"),
    ("/dispenser/food_dispenser.", "distributeur", "un distributeur de nourriture"),
    ("/storage/imports_warehouse.", "entrepot", "l'entrepôt des importations"),
    ("/mines/mine_administration.", "administration_mine", "l'administration de la mine"),
    ("/mines/changing_rooms.", "vestiaires", "les vestiaires de la mine"),
    ("/mines/mine_portal.", "entree_mine", "l'entrée de la mine"),
    ("/mines/mine_maintenance.", "atelier_mine", "l'atelier de maintenance de la mine"),
];

/// Ce qu'est un bâtiment d'après sa scène : `(identifiant, nom)`.
pub fn building_kind(scenename: &str) -> Option<(&'static str, &'static str)> {
    BUILDINGS.iter().find(|(frag, _, _)| scenename.contains(frag)).map(|(_, id, label)| (*id, *label))
}

/// Les noms de lieux qu'une définition peut donner (repères et bâtiments).
pub fn place_names() -> impl Iterator<Item = &'static str> {
    LANDMARKS.iter().map(|l| l.1).chain(BUILDINGS.iter().map(|b| b.1))
}

/// Le lieu `id` (un de [`place_names`]) le plus proche que le PNJ voit, devant sa
/// façade et dans le repère de la planète. `None` tant qu'il n'en voit aucun.
pub fn place_named(world: &WorldView, wd: &WorldData, id: &str) -> Option<Place> {
    let radius = wd.radius_m();
    let (me, frame) = (my_planet_position(world, radius)?, planet_frame(world)?);
    let landmark = LANDMARKS.iter().find(|l| l.1 == id);
    let building = BUILDINGS.iter().find(|b| b.1 == id);
    let label = landmark.map(|l| l.2).or(building.map(|b| b.2))?;
    let (uuid, at, _) = world
        .objects
        .iter()
        .filter(|o| match landmark {
            Some(l) => o.object_type == l.0,
            None => o.scenename.as_deref().and_then(building_kind).is_some_and(|(b, _)| b == id),
        })
        .filter_map(|o| {
            let at = object_planet_position(world, &o.uuid, radius)?;
            Some((o.uuid.clone(), at, geo::arc_m(me, at, radius)))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    let gap = half_extent(world, &uuid).map_or(STAND_OFF_M, |h| h + 2.0);
    Some(Place { id: id.to_string(), desc: describe(label, me, at, radius), frame, position: stand_off_by(me, at, gap) })
}

/// Demi-diagonale de l'empreinte au sol d'un objet, si le jeu l'a donnée.
fn half_extent(world: &WorldView, id: &str) -> Option<f64> {
    let o = world.objects.get(id)?;
    let f = o.props.get("footprint")?;
    let (hx, hy) = (f.get("hx")?.as_f64()?, f.get("hy")?.as_f64()?);
    Some((hx * hx + hy * hy).sqrt())
}

/// Direction (8 points) pour aller de `from` à `to`, en `(lon, lat)` degrés.
pub fn compass(from: (f64, f64), to: (f64, f64)) -> &'static str {
    let (l1, p1, l2, p2) = (from.0.to_radians(), from.1.to_radians(), to.0.to_radians(), to.1.to_radians());
    let dl = l2 - l1;
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    let deg = y.atan2(x).to_degrees().rem_euclid(360.0);
    const NAMES: [&str; 8] =
        ["nord", "nord-est", "est", "sud-est", "sud", "sud-ouest", "ouest", "nord-ouest"];
    NAMES[((deg / 45.0).round() as usize) % 8]
}

/// « au nord », « à l'est » : la direction avec sa préposition.
pub fn toward(direction: &str) -> String {
    match direction {
        "est" | "ouest" => format!("à l'{direction}"),
        d => format!("au {d}"),
    }
}

/// « 340 m » ou « 1,2 km ».
pub fn distance_label(m: f64) -> String {
    if m < 1000.0 {
        format!("{:.0} m", m.max(1.0))
    } else {
        format!("{:.1} km", m / 1000.0).replace('.', ",")
    }
}

fn kind_label(k: VillageKind) -> &'static str {
    match k {
        VillageKind::Mining => "village minier",
        VillageKind::Factory => "village d'usines",
        VillageKind::RailwayCity => "grande gare",
        VillageKind::City => "ville",
        VillageKind::Other => "lieu",
    }
}

/// L'objet `planet` dont le PNJ descend : repère des ordres de déplacement.
fn planet_frame(world: &WorldView) -> Option<String> {
    let mut cursor = world.my_parent();
    for _ in 0..16 {
        let id = cursor.filter(|c| !c.is_empty())?;
        let (is_planet, parent) = {
            let o = world.objects.get(&id)?;
            (o.object_type == "planet", o.parent_id.clone())
        };
        if is_planet {
            return Some(id);
        }
        cursor = parent;
    }
    None
}

/// Un point à `STAND_OFF_M` de `target`, côté `me`.
fn stand_off(me: Vec3, target: Vec3) -> Vec3 {
    stand_off_by(me, target, STAND_OFF_M)
}

/// Un point à `gap` mètres de `target`, côté `me`.
fn stand_off_by(me: Vec3, target: Vec3, gap: f64) -> Vec3 {
    let d = geo::sub(target, me);
    let len = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
    if len <= gap {
        return me;
    }
    geo::sub(target, geo::scale(d, gap / len))
}

fn describe(label: &str, me: Vec3, at: Vec3, radius: f64) -> String {
    let d = geo::arc_m(me, at, radius);
    format!(
        "{label}, à {} {}",
        distance_label(d),
        toward(compass(geo::unit_to_lonlat(me), geo::unit_to_lonlat(at)))
    )
}

/// Le point où monter dans `vehicle` : à sa portière conducteur d'après le plan de
/// scène (comme `drive_to_factory`), dans le repère de la planète. `None` sans
/// plan de scène, ou hors planète : l'appelant se rabat sur un point près du centre.
pub fn vehicle_door_place(
    world: &WorldView,
    wd: &WorldData,
    vehicle: &str,
    label: String,
    pref: crate::actions::vehicle_access::SeatPref,
) -> Option<Place> {
    let frame = planet_frame(world)?;
    let scene = {
        let o = world.objects.get(vehicle)?;
        o.property("scenename")?.as_str()?.to_string()
    };
    let layouts = crate::scene_layouts::SceneLayouts::shared();
    let layout = layouts.get(crate::scene_layouts::normalize(&scene))?;
    // La portière de la place qu'on va prendre (libre, selon la préférence) : le côté
    // passager n'est pas le côté du conducteur. À défaut, celle du siège conducteur.
    let seat_door = {
        let o = world.objects.get(vehicle)?;
        crate::actions::vehicle_access::candidate_seats(&o, pref).into_iter().find_map(|s| s.door)
    };
    let door_id = match seat_door {
        Some(d) => d,
        None => layout.driver_seat()?.door_id.clone(),
    };
    let door = layout.door(&door_id)?;
    let position = crate::actions::driving::object_point_to_planet(world, vehicle, door.approach(), wd.radius_m())?;
    Some(Place { id: "vehicule".to_string(), desc: label, frame, position })
}

/// Destinations où conduire le véhicule `vehicle` : villages d'usines joignables par
/// la route, les plus proches d'abord (3 au plus). Le premier de la liste est `usine`
/// quand la configuration de routage désigne une usine pour le village minier du PNJ ;
/// `Place::frame` porte le **nom du village** (pas un repère) pour ces lieux.
pub fn drive_destinations(world: &WorldView, wd: &WorldData, vehicle: &str) -> Vec<Place> {
    let radius = wd.radius_m();
    let Some(here) = object_planet_position(world, vehicle, radius) else {
        return Vec::new();
    };
    let usual = wd
        .home_mining_village(here)
        .and_then(|m| wd.factory_destination(&m.name, None))
        .map(|v| v.name.clone());
    let mut out = Vec::new();
    for (v, crow_m) in crate::actions::drive_to_factory::factory_destinations(wd, here).into_iter().take(3) {
        let is_usual = usual.as_deref() == Some(v.name.as_str());
        let label = format!(
            "village d'usines {}{}, à {} {} (par la route)",
            v.name,
            if is_usual { " (l'usine habituelle)" } else { "" },
            distance_label(crow_m),
            toward(compass(geo::unit_to_lonlat(here), geo::unit_to_lonlat(wd.village_position(&v)))),
        );
        out.push(Place {
            id: if is_usual { "usine".to_string() } else { v.name.to_ascii_lowercase() },
            desc: label,
            frame: v.name.clone(),
            position: wd.village_position(&v),
        });
    }
    // L'usine habituelle d'abord.
    out.sort_by_key(|p| p.id != "usine");
    out
}

/// Lieux utiles autour du PNJ : repères en vue puis lieux de la carte, les plus
/// proches d'abord. Vide si le PNJ n'est pas sur la planète de la carte.
pub fn map_places(world: &WorldView, wd: &WorldData) -> Vec<Place> {
    let radius = wd.radius_m();
    let (Some(me), Some(frame)) = (my_planet_position(world, radius), planet_frame(world)) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    for (object_type, id, label) in LANDMARKS {
        let nearest = world
            .objects
            .iter()
            .filter(|o| o.object_type == object_type)
            .filter_map(|o| {
                let at = object_planet_position(world, &o.uuid, radius)?;
                Some((at, geo::arc_m(me, at, radius)))
            })
            .filter(|(_, d)| *d <= LANDMARK_RANGE_M)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, _)) = nearest {
            out.push(Place {
                id: id.to_string(),
                desc: describe(label, me, at, radius),
                frame: frame.clone(),
                position: stand_off(me, at),
            });
        }
    }

    // Les bâtiments en vue, un par sorte (le plus proche), devant leur façade.
    let mut buildings: Vec<(&str, &str, Vec3, f64, Option<f64>)> = Vec::new();
    for o in world.objects.iter() {
        let Some((id, label)) = o.scenename.as_deref().and_then(building_kind) else { continue };
        let Some(at) = object_planet_position(world, &o.uuid, radius) else { continue };
        let d = geo::arc_m(me, at, radius);
        if d > BUILDING_RANGE_M {
            continue;
        }
        match buildings.iter_mut().find(|b| b.0 == id) {
            Some(b) if b.3 <= d => {}
            Some(b) => *b = (id, label, at, d, half_extent(world, &o.uuid)),
            None => buildings.push((id, label, at, d, half_extent(world, &o.uuid))),
        }
    }
    buildings.sort_by(|a, b| a.3.total_cmp(&b.3));
    for (id, label, at, _, half) in buildings.into_iter().take(BUILDING_PLACES) {
        out.push(Place {
            id: id.to_string(),
            desc: describe(label, me, at, radius),
            frame: frame.clone(),
            position: stand_off_by(me, at, half.map_or(STAND_OFF_M, |h| h + 2.0)),
        });
    }

    let first_poi = out.len();
    let mut pois: Vec<_> = wd
        .villages
        .all
        .iter()
        .map(|v| (v, geo::arc_m(v.unit, me, radius)))
        .filter(|(_, d)| *d <= MAP_RANGE_M)
        .collect();
    pois.sort_by(|a, b| a.1.total_cmp(&b.1));
    // La carte place les villages sur la sphère de référence ; le PNJ est à
    // l'altitude du terrain (plusieurs km d'écart au rayon moyen). Viser la
    // sphère enverrait l'ordre sous terre : on garde l'altitude du PNJ.
    let my_radius = (me.x * me.x + me.y * me.y + me.z * me.z).sqrt();
    for (v, _) in pois.into_iter().take(MAP_PLACES) {
        let at = geo::scale(v.unit, my_radius);
        out.push(Place {
            id: v.name.to_ascii_lowercase(),
            desc: describe(&format!("{} {}", kind_label(v.kind), v.name), me, at, radius),
            frame: frame.clone(),
            position: at,
        });
    }
    // L'objet « village » en vue et le lieu de la carte sont le même endroit : on
    // garde celui qui a un nom.
    let named: Vec<Vec3> = out[first_poi..].iter().map(|p| p.position).collect();
    out.retain(|p| {
        p.id != "village" || named.iter().all(|n| geo::arc_m(*n, p.position, radius) > VILLAGE_DUP_M)
    });
    out
}

/// Deux « villages » plus proches que ça sont le même.
const VILLAGE_DUP_M: f64 = 500.0;

/// « Tu es à 340 m au nord de M0012 (village minier). » : où se trouve le PNJ,
/// d'après la carte. `None` hors de la planète ou loin de tout lieu.
pub fn orientation_line(world: &WorldView, wd: &WorldData) -> Option<String> {
    let radius = wd.radius_m();
    let me = my_planet_position(world, radius)?;
    let (v, d) = wd
        .villages
        .all
        .iter()
        .map(|v| (v, geo::arc_m(v.unit, me, radius)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let at = wd.village_position(v);
    let here = geo::unit_to_lonlat(me);
    // Dans l'enceinte du lieu, ou à une distance parlante.
    if d <= v.radius_m.max(1.0) {
        Some(format!("Tu te trouves dans {} {} (sur la carte).", kind_label(v.kind), v.name))
    } else if d <= 30_000.0 {
        Some(format!(
            "Le lieu le plus proche sur la carte est {} {}, à {} {}.",
            kind_label(v.kind),
            v.name,
            distance_label(d),
            toward(compass(here, geo::unit_to_lonlat(at)))
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::horizon::messages::{GorcFrame, GorcKind};

    fn wd() -> std::sync::Arc<WorldData> {
        WorldData::shared().expect("les données tarsis_3 du dépôt")
    }

    fn enter(w: &WorldView, kind: &str, id: &str, parent: Option<&str>, pos: Vec3) {
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: if kind == "player" { 0 } else { 6 },
            object_id: id.into(),
            object_type: kind.into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({
                "position": {"x": pos.x, "y": pos.y, "z": pos.z},
                "parent_id": parent.unwrap_or(""),
            }),
        });
    }

    /// Monde où le PNJ « me » est posé sur la planète à `at` (repère planète).
    fn world_at(at: Vec3) -> WorldView {
        let w = WorldView::new("me".into());
        enter(&w, "planet", "pl", None, Vec3::default());
        enter(&w, "player", "me", Some("pl"), at);
        w
    }

    /// Un point à `dist` m (vers l'est) du centre du village `name`.
    fn near_village(name: &str, east_m: f64) -> Vec3 {
        let wd = wd();
        let v = wd.villages.by_name(name).expect("village");
        let c = wd.village_position(v);
        let (lon, lat) = geo::unit_to_lonlat(c);
        let dlon = (east_m / (wd.radius_m() * lat.to_radians().cos())).to_degrees();
        geo::scale(geo::lonlat_to_unit(lon + dlon, lat), wd.radius_m())
    }

    #[test]
    fn compass_points() {
        let o = (10.0, 20.0);
        assert_eq!(compass(o, (10.0, 21.0)), "nord");
        assert_eq!(compass(o, (10.0, 19.0)), "sud");
        assert_eq!(compass(o, (11.0, 20.0)), "est");
        assert_eq!(compass(o, (9.0, 20.0)), "ouest");
        assert_eq!(compass(o, (11.0, 21.0)), "nord-est");
        assert_eq!(compass(o, (9.0, 19.0)), "sud-ouest");
        // Traverse l'antiméridien.
        assert_eq!(compass((179.5, 0.0), (-179.5, 0.0)), "est");
    }

    #[test]
    fn distance_labels() {
        assert_eq!(distance_label(0.2), "1 m");
        assert_eq!(distance_label(340.4), "340 m");
        assert_eq!(distance_label(1234.0), "1,2 km");
    }

    #[test]
    fn says_where_the_npc_is_and_what_is_around_from_the_real_map() {
        let wd = wd();
        let village = wd.villages.of_kind(VillageKind::Mining).next().unwrap();
        let name = village.name.clone();
        // Dans l'enceinte du village : il le dit.
        let inside = world_at(near_village(&name, 10.0));
        let line = orientation_line(&inside, &wd).expect("une orientation");
        assert!(line.contains("dans") && line.contains(&name), "{line}");
        // Au-delà de son rayon, à l'est : le village est à l'ouest, avec la distance.
        let east = village.radius_m + 700.0;
        let w = world_at(near_village(&name, east));
        let line = orientation_line(&w, &wd).expect("une orientation");
        assert!(line.contains(&name) && line.contains("à l'ouest"), "{line}");
        assert!(line.contains(&distance_label(east)), "distance annoncée : {line}");

        let places = map_places(&w, &wd);
        let ids: Vec<&str> = places.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids[0], name.to_ascii_lowercase(), "le plus proche d'abord : {ids:?}");
        assert!(places.len() <= MAP_PLACES);
        assert_eq!(places[0].frame, "pl", "les ordres visent la planète");
        assert!(places[0].desc.contains("à l'ouest"), "{}", places[0].desc);
    }

    #[test]
    fn landmarks_in_view_become_places_a_few_metres_short() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let me = near_village(&name, 0.0);
        let w = world_at(me);
        // Un pont élévateur à ~60 m à l'est.
        let lift = near_village(&name, 60.0);
        enter(&w, "vehicle_lift", "lift", Some("pl"), lift);
        let places = map_places(&w, &wd);
        let garage = places.iter().find(|p| p.id == "garage").expect("garage");
        assert!(garage.desc.contains("garage") && garage.desc.contains("à l'est"), "{}", garage.desc);
        let to_lift = geo::arc_m(garage.position, lift, wd.radius_m());
        assert!((to_lift - STAND_OFF_M).abs() < 0.5, "à {STAND_OFF_M} m du repère, pas dessus : {to_lift}");
    }

    #[test]
    fn buildings_in_view_are_named_by_their_scene_and_reached_at_their_door() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let w = world_at(near_village(&name, 0.0));
        let building = |id: &str, scene: &str, east: f64, footprint: Option<(f64, f64)>| {
            enter(&w, "simple_building", id, Some("pl"), near_village(&name, east));
            let mut o = w.objects.get_mut(id).unwrap();
            o.scenename = Some(format!("scenes/_universe/structures/{scene}.tscn"));
            if let Some((hx, hy)) = footprint {
                o.props.insert("footprint".into(), json!({"hx": hx, "hy": hy, "yaw": 0.0}));
            }
        };
        building("hall", "buildings/civic/town_hall", 80.0, Some((6.0, 8.0)));
        building("canteen_far", "buildings/commerce/canteen", 300.0, None);
        building("canteen", "buildings/commerce/canteen", 120.0, None);
        building("box", "props/containers/container_standard_a_1200x240x240", 20.0, None);
        building("bar_away", "buildings/commerce/bar", BUILDING_RANGE_M + 200.0, None);
        let places = map_places(&w, &wd);
        let ids: Vec<&str> = places.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids.iter().filter(|i| **i == "cantine").count(), 1, "{ids:?}");
        assert!(!ids.contains(&"bar"), "trop loin : {ids:?}");
        let hall = places.iter().find(|p| p.id == "mairie").expect("mairie");
        assert!(hall.desc.starts_with("la mairie, à 80 m à l'est"), "{}", hall.desc);
        // Devant la façade : demi-diagonale (10 m) + 2 m, pas au centre.
        let to_hall = geo::arc_m(hall.position, near_village(&name, 80.0), wd.radius_m());
        assert!((to_hall - 12.0).abs() < 0.5, "{to_hall}");
        let canteen = places.iter().find(|p| p.id == "cantine").unwrap();
        assert!(canteen.desc.contains("120 m"), "la plus proche : {}", canteen.desc);
    }

    #[test]
    fn the_village_object_and_its_map_entry_are_listed_once() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let w = world_at(near_village(&name, 0.0));
        enter(&w, "poi_village", "vil", Some("pl"), near_village(&name, 30.0));
        let ids: Vec<String> = map_places(&w, &wd).into_iter().map(|p| p.id).collect();
        assert!(ids.contains(&name.to_ascii_lowercase()), "{ids:?}");
        assert!(!ids.contains(&"village".to_string()), "doublon : {ids:?}");
    }

    #[test]
    fn map_targets_keep_the_npcs_altitude_not_the_reference_sphere() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        // Le PNJ se tient 5 km au-dessus du rayon de référence (relief de la planète).
        let me = near_village(&name, 300.0);
        let up = geo::scale(geo::normalized(me), 5_500.0);
        let high = Vec3 { x: me.x + up.x, y: me.y + up.y, z: me.z + up.z };
        let w = world_at(high);
        let places = map_places(&w, &wd);
        let village = places.iter().find(|p| p.id == name.to_ascii_lowercase()).expect("village");
        let norm = |v: Vec3| (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
        assert!((norm(village.position) - norm(high)).abs() < 1.0, "même altitude que le PNJ");
        let d = ((village.position.x - high.x).powi(2)
            + (village.position.y - high.y).powi(2)
            + (village.position.z - high.z).powi(2))
        .sqrt();
        assert!(d < 1_000.0, "l'ordre vise le village (≈300 m), pas un point à 5 km : {d:.0} m");
    }

    #[test]
    fn the_vehicle_place_is_its_drivers_door_not_its_centre() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let w = world_at(near_village(&name, 0.0));
        let truck = near_village(&name, 20.0);
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 6,
            object_id: "truck".into(),
            object_type: "vehicle".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({
                "position": {"x": truck.x, "y": truck.y, "z": truck.z},
                "parent_id": "pl",
                "scenename": "res://scenes/_universe/vehicles/ground/trucks/truck.tscn",
            }),
        });
        let place = vehicle_door_place(&w, &wd, "truck", "x".into(), crate::actions::vehicle_access::SeatPref::Driver).expect("plan de scène du camion");
        assert_eq!((place.id.as_str(), place.frame.as_str()), ("vehicule", "pl"));
        let (dx, dy, dz) = (place.position.x - truck.x, place.position.y - truck.y, place.position.z - truck.z);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        // Le point d'approche de la portière conducteur du plan de scène :
        // (-1,777 ; 0 ; -0,6) dans le repère du camion, soit ≈ 1,88 m de son centre.
        assert!((d - 1.8755).abs() < 0.01, "{d:.3} m");
        // Même résultat par la liste de lieux du PNJ.
        let spec: crate::npc::spec::NpcSpec = serde_json::from_value(json!({"uuid": "u"})).unwrap();
        let places = crate::llm::perception::known_places(&spec, &crate::npc::state::NpcState::new(), &w, Some(&wd));
        let v = places.iter().find(|p| p.id == "vehicule").expect("lieu vehicule");
        assert!(v.desc.contains("portière"), "{}", v.desc);
    }

    #[test]
    fn drive_destinations_are_reachable_factory_villages_usual_one_first() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let w = world_at(near_village(&name, 0.0));
        enter(&w, "vehicle", "truck", Some("pl"), near_village(&name, 20.0));
        let dests = drive_destinations(&w, &wd, "truck");
        assert!(!dests.is_empty() && dests.len() <= 3, "{dests:?}");
        for d in &dests {
            let v = wd.villages.by_name(&d.frame).expect("le nom du village est porté par `frame`");
            assert_eq!(v.kind, VillageKind::Factory);
            assert!(d.desc.contains("par la route"), "{}", d.desc);
        }
        let usual = wd.factory_destination(&name, None).map(|v| v.name.clone());
        if let Some(usual) = usual {
            assert_eq!(dests[0].id, "usine", "l'usine habituelle d'abord");
            assert_eq!(dests[0].frame, usual);
        }
        let mut ids: Vec<&str> = dests.iter().map(|d| d.id.as_str()).collect();
        ids.dedup();
        assert_eq!(ids.len(), dests.len(), "identifiants distincts");
    }

    #[test]
    fn toward_has_the_right_preposition() {
        assert_eq!(toward("nord-est"), "au nord-est");
        assert_eq!(toward("est"), "à l'est");
        assert_eq!(toward("ouest"), "à l'ouest");
    }

    #[test]
    fn far_landmarks_are_not_offered() {
        let wd = wd();
        let name = wd.villages.of_kind(VillageKind::Mining).next().unwrap().name.clone();
        let w = world_at(near_village(&name, 0.0));
        enter(&w, "vehicle_lift", "far", Some("pl"), near_village(&name, LANDMARK_RANGE_M + 500.0));
        assert!(map_places(&w, &wd).iter().all(|p| p.id != "garage"));
    }

    #[test]
    fn nothing_when_the_npc_is_not_on_the_planet() {
        let wd = wd();
        // Repère racine, petites coordonnées : ni planète ni position planétaire.
        let w = WorldView::new("me".into());
        enter(&w, "player", "me", None, Vec3 { x: 1000.0, y: 0.0, z: 1000.0 });
        assert!(map_places(&w, &wd).is_empty());
        assert_eq!(orientation_line(&w, &wd), None);
    }
}
