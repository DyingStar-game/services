//! Perception (lot 2) : transforme `WorldView` + `NpcSpec` en un état structuré,
//! puis en texte pour le prompt. Pur et sans réseau, donc testable avec un
//! monde construit à la main.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{
    horizon::messages::Vec3,
    npc::{
        spec::NpcSpec,
        state::{NpcState, NpcStatus},
    },
    world::view::WorldView,
};

/// Au-delà, un joueur n'est pas interpellé (on l'entend de moins loin : [`EARSHOT_M`]).
pub const TALK_RANGE_M: f64 = 15.0;
/// Portée (m) d'une voix : 8 m, et deux de plus pour celui qui fait un pas pendant sa phrase (le canal de
/// parole d'Horizon, `player_def.json`).
const EARSHOT_M: f64 = 10.0;
/// A shout is heard from here (the game's SayMessage.SHOUT_RANGE_M). Past [`EARSHOT_M`] it is known, not answered.
const SHOUT_M: f64 = 25.0;
/// Âge maximal d'une réplique entendue pour encore mériter une réponse.
pub const HEARD_MAX_AGE: Duration = Duration::from_secs(20);
/// Joueurs listés dans le prompt (les plus proches) : borne la taille du contexte.
const MAX_NEARBY: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct NearbyPlayer {
    pub uuid: String,
    pub name: Option<String>,
    pub distance_m: f64,
    pub is_npc: bool,
}

/// Une réplique entendue, avec l'instant où elle a été répliquée (clé de
/// déduplication : une même réplique n'est traitée qu'une fois).
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub uuid: String,
    pub name: Option<String>,
    pub text: String,
    pub at: Instant,
    /// L'émetteur est un PNJ (propriété répliquée `is_npc`), pas une personne.
    pub is_npc: bool,
    /// The language the game client said it in (« fr »), when it told.
    pub lang: Option<String>,
    /// Said to this very character (not to whoever is around).
    pub to_me: bool,
}

/// Un véhicule en vue.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenVehicle {
    pub uuid: String,
    pub distance_m: f64,
}

/// Au-delà, un véhicule n'est pas proposé comme destination.
pub const VEHICLE_RANGE_M: f64 = 500.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Perception {
    /// Véhicules en vue, du plus proche au plus lointain (3 au plus).
    pub vehicles: Vec<SeenVehicle>,
    /// Joueurs à portée de parole, du plus proche au plus lointain.
    pub nearby: Vec<NearbyPlayer>,
    /// Répliques récentes des joueurs proches, de la plus ancienne à la plus récente.
    pub heard: Vec<Heard>,
    /// Répliques entendues mais dites à quelqu'un d'autre : il n'y répond pas, il s'en souvient un moment.
    pub overheard: Vec<Overheard>,
}

/// A line said near him to someone else.
#[derive(Debug, Clone, PartialEq)]
pub struct Overheard {
    /// Uuid of who it was said to.
    pub to: Option<String>,
    pub from: String,
    pub from_name: Option<String>,
    pub to_name: Option<String>,
    pub text: String,
    pub at: Instant,
}

impl Perception {
    pub fn player(&self, uuid: &str) -> Option<&NearbyPlayer> {
        self.nearby.iter().find(|p| p.uuid == uuid)
    }
}

/// The language NPCs speak among themselves: the game language of the nearest player who has spoken, who may be
/// reading them; French, the language they are written in, when there is none.
fn language_around(world: &WorldView) -> String {
    let me = world.my_global_position();
    let far =
        |p: &crate::world::state::PlayerState| match (me, world.resolve_global(p.position, p.parent_id.as_deref())) {
            (Some(a), Some(b)) => (a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2),
            _ => f64::MAX,
        };
    world
        .players
        .iter()
        .filter(|p| !p.is_npc && p.conversation_lang.is_some())
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .and_then(|p| p.conversation_lang.clone())
        .unwrap_or_else(|| "fr".into())
}

/// Lit le monde. Sans position propre résoluble, ne perçoit personne (comme
/// `detect_player_and_greet` : jamais de distance mesurée depuis l'origine).
pub fn perceive(world: &WorldView, now: Instant) -> Perception {
    let Some(here) = world.my_global_position() else {
        return Perception::default();
    };
    let mut nearby = Vec::new();
    let mut heard = Vec::new();
    let around = language_around(world);
    let mut overheard = Vec::new();
    for p in world.players.iter().filter(|p| !p.is_parleur()) {
        let Some(there) = world.resolve_global(p.position, p.parent_id.as_deref()) else {
            continue;
        };
        let d = ((there.x - here.x).powi(2) + (there.y - here.y).powi(2) + (there.z - here.z).powi(2)).sqrt();
        // Une phrase dite à quelqu'un d'autre n'est pas pour lui : il ne la traite pas.
        let line = p
            .conversation_since
            .filter(|at| now.saturating_duration_since(*at) <= HEARD_MAX_AGE)
            .filter(|_| d <= if p.shouted { SHOUT_M } else { EARSHOT_M })
            .and_then(|at| p.conversation.as_ref().filter(|t| !t.trim().is_empty()).map(|t| (t, at)));
        let (line, aside) = if p.speaks_to(&world.my_uuid) && d <= EARSHOT_M { (line, None) } else { (None, line) };
        if let Some((text, at)) = aside {
            overheard.push(Overheard {
                from: p.uuid.clone(),
                to: p.conversation_to.clone(),
                from_name: p.name.clone(),
                to_name: p.conversation_to.as_deref().and_then(|to| world.players.get(to)?.name.clone()),
                text: text.clone(),
                at,
            });
        }
        if d > TALK_RANGE_M && line.is_none() {
            continue;
        }
        nearby.push(NearbyPlayer { uuid: p.uuid.clone(), name: p.name.clone(), distance_m: d, is_npc: p.is_npc });
        if let Some((text, at)) = line {
            heard.push(Heard {
                uuid: p.uuid.clone(),
                name: p.name.clone(),
                text: text.clone(),
                at,
                is_npc: p.is_npc,
                lang: if p.is_npc { Some(around.clone()) } else { p.conversation_lang.clone() },
                to_me: p.conversation_to.is_some(),
            });
        }
    }
    nearby.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
    nearby.truncate(MAX_NEARBY);
    heard.sort_by_key(|h| h.at);
    let mut vehicles: Vec<SeenVehicle> = world
        .objects
        .iter()
        .filter(|o| o.object_type == "vehicle")
        .filter_map(|o| {
            let g = world.resolve_global(o.position, o.parent_id.as_deref())?;
            let d = ((g.x - here.x).powi(2) + (g.y - here.y).powi(2) + (g.z - here.z).powi(2)).sqrt();
            (d <= VEHICLE_RANGE_M).then(|| SeenVehicle { uuid: o.uuid.clone(), distance_m: d })
        })
        .collect();
    vehicles.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
    vehicles.truncate(3);
    overheard.sort_by_key(|o| o.at);
    Perception { nearby, heard, overheard, vehicles }
}

/// Un lieu nommé que le PNJ peut rejoindre (`go_to_place`).
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Identifiant montré au modèle.
    pub id: String,
    /// Ce que c'est, avec distance et direction quand on les connaît : sans
    /// ça, le modèle choisit n'importe quel lieu (le seul : `maison`).
    pub desc: String,
    /// Repère (uuid de l'objet) dans lequel `position` est exprimée.
    pub frame: String,
    pub position: Vec3,
}

/// Où s'arrêter pour monter dans le véhicule en vue le plus proche : à sa portière
/// conducteur d'après le plan de scène quand la carte est connue, sinon à
/// `VEHICLE_STAND_M` du véhicule, côté PNJ, dans le repère du PNJ (comme
/// `follow_player`). `None` sans véhicule en vue.
pub fn vehicle_place(
    world: &WorldView,
    map: Option<&crate::world_data::WorldData>,
    pref: crate::actions::vehicle_access::SeatPref,
) -> Option<Place> {
    let near = perceive(world, Instant::now()).vehicles.first().cloned()?;
    if let Some(place) = map.and_then(|wd| {
        super::geography::vehicle_door_place(
            world,
            wd,
            &near.uuid,
            format!("le véhicule le plus proche, à {:.0} m (tu t'arrêtes à sa portière)", near.distance_m),
            pref,
        )
    }) {
        return Some(place);
    }
    let (here, local) = (world.my_global_position()?, world.my_position()?);
    let v = world.objects.get(&near.uuid)?;
    let g = world.resolve_global(v.position, v.parent_id.as_deref())?;
    let k = (VEHICLE_STAND_M / near.distance_m.max(f64::EPSILON)).min(1.0);
    Some(Place {
        id: "vehicle".into(),
        desc: format!("le véhicule le plus proche, à {:.0} m", near.distance_m),
        frame: world.my_parent().unwrap_or_default(),
        position: Vec3 {
            x: local.x + (g.x - here.x) + (here.x - g.x) * k,
            y: local.y + (g.y - here.y) + (here.y - g.y) * k,
            z: local.z + (g.z - here.z) + (here.z - g.z) * k,
        },
    })
}

/// Distance (m) de conversation : sous ce seuil le PNJ ne s'approche pas ; au-delà, quand le
/// joueur lui parle, il vient jusqu'à `CONVERSATION_STAND_M`.
pub const CONVERSATION_START_M: f64 = 2.6;
pub const CONVERSATION_STAND_M: f64 = 2.0;

/// Un point à `stand_m` du joueur `uuid`, côté PNJ, dans le repère du PNJ (comme
/// `follow_player`) : où s'arrêter pour lui parler. `None` si l'un des deux n'a pas de
/// position résoluble.
pub fn player_place(world: &WorldView, uuid: &str, stand_m: f64) -> Option<Place> {
    let (here, local) = (world.my_global_position()?, world.my_position()?);
    let p = world.players.get(uuid)?;
    let g = world.resolve_global(p.position, p.parent_id.as_deref())?;
    let d = ((g.x - here.x).powi(2) + (g.y - here.y).powi(2) + (g.z - here.z).powi(2)).sqrt();
    let k = (stand_m / d.max(f64::EPSILON)).min(1.0);
    Some(Place {
        id: "player".into(),
        desc: format!("le joueur qui te parle, à {d:.0} m"),
        frame: world.my_parent().unwrap_or_default(),
        position: Vec3 {
            x: local.x + (g.x - here.x) + (here.x - g.x) * k,
            y: local.y + (g.y - here.y) + (here.y - g.y) * k,
            z: local.z + (g.z - here.z) + (here.z - g.z) * k,
        },
    })
}

/// Lieux connus, du plus utile au moins utile : le véhicule en vue, les repères
/// et lieux de la carte (si fournie), puis ceux du roster et enfin le domicile
/// (mémorisé au spawn quand le roster n'en donne pas) : `maison` en dernier,
/// pour que le modèle n'y retourne pas par défaut.
pub fn known_places(
    spec: &NpcSpec,
    state: &NpcState,
    world: &WorldView,
    map: Option<&crate::world_data::WorldData>,
) -> Vec<Place> {
    let mut out = Vec::new();
    out.extend(vehicle_place(world, map, crate::actions::vehicle_access::SeatPref::Driver));
    if let Some(wd) = map {
        out.extend(super::geography::map_places(world, wd));
    }
    let mut add = |id: &str, desc: &str, p: &Option<crate::npc::spec::PlaceWhereWork>| {
        if let Some(p) = p {
            out.push(Place { id: id.into(), desc: desc.into(), frame: p.uuid.clone(), position: p.position });
        }
    };
    add("work", "ton lieu de travail", &spec.place_where_work);
    const HOME: &str = "ton domicile, où tu dors : n'y retourne que si on te demande de rentrer";
    if spec.home.is_some() {
        add("home", HOME, &spec.home);
    } else if let Some(pos) = state
        .get(crate::actions::go_to_place::HOME_POSITION_KEY)
        .and_then(|v: Value| serde_json::from_value::<Vec3>(v).ok())
    {
        let frame = state
            .get(crate::actions::go_to_place::HOME_PARENT_KEY)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        out.push(Place { id: "home".into(), desc: HOME.into(), frame, position: pos });
    }
    out
}

/// Distance (m) à laquelle le PNJ s'arrête d'un véhicule.
const VEHICLE_STAND_M: f64 = 2.0;

fn status_label(s: NpcStatus) -> &'static str {
    match s {
        NpcStatus::Idle => "tu n'as rien de particulier à faire",
        NpcStatus::AtHome => "tu es chez toi",
        NpcStatus::GoingToWork => "tu te rends à ton travail",
        NpcStatus::AtWork => "tu es à ton poste de travail",
        NpcStatus::OnBreak => "tu es en pause",
        NpcStatus::Driving => "tu conduis",
        NpcStatus::GoingHome => "tu rentres chez toi",
        NpcStatus::Walking => "tu te promènes",
        NpcStatus::Sheltering => "tu te mets à l'abri de la tempête et tu attends la fin de l'alerte",
        NpcStatus::Following => "tu suis un joueur qui t'a intrigué",
        NpcStatus::WalkPause => "tu t'es arrêté pendant ta promenade",
    }
}

/// Texte de situation du prompt. Les noms de joueurs sont du contenu non
/// fiable : nettoyés et bornés ici, comme leurs répliques le sont ailleurs.
pub fn render_situation(npc_name: &str, status: NpcStatus, p: &Perception, places: &[Place]) -> String {
    use super::validate::sanitize_text;
    let label = |n: &Option<String>| match n.as_deref().map(sanitize_text).filter(|s| !s.is_empty()) {
        Some(n) => n.chars().take(32).collect::<String>(),
        None => "inconnu".to_string(),
    };
    let mut s = format!("Tu t'appelles {}. Actuellement, {}.", sanitize_text(npc_name), status_label(status));
    if p.nearby.is_empty() {
        s.push_str("\nPersonne n'est près de toi.");
    } else {
        s.push_str("\nJoueurs près de toi (identifiant à reprendre dans `to`) :");
        for n in &p.nearby {
            s.push_str(&format!("\n- {} [{}] à {:.0} m", label(&n.name), n.uuid, n.distance_m));
        }
    }
    match p.vehicles.first() {
        Some(v) => s.push_str(&format!(
            "\nVéhicules en vue : {} (le plus proche à {:.0} m, lieu `vehicule`).",
            p.vehicles.len(),
            v.distance_m
        )),
        None => s.push_str("\nTu ne vois aucun véhicule d'ici : ne prétends pas en connaître un."),
    }
    if !places.is_empty() {
        s.push_str("\nLieux que tu peux rejoindre (reprends l'identifiant dans `place_id`) :");
        for p in places {
            s.push_str(&format!("\n- {} : {}", p.id, super::validate::sanitize_text(&p.desc)));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::horizon::messages::{GorcFrame, GorcKind};

    fn frame(kind: GorcKind, id: &str, data: serde_json::Value) -> GorcFrame {
        GorcFrame {
            kind,
            channel: 0,
            object_id: id.into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data,
        }
    }

    fn at(world: &WorldView, id: &str, x: f64) {
        world.apply(&frame(GorcKind::ZoneEnter, id, serde_json::json!({"position": {"x": x, "y": 0.0, "z": 1000.0}})));
    }

    fn say(world: &WorldView, id: &str, text: &str) {
        world.apply(&frame(GorcKind::UpdateProperty, id, serde_json::json!({ "conversation": text })));
    }

    fn world() -> WorldView {
        let w = WorldView::new("self".into());
        at(&w, "self", 1000.0);
        w
    }

    #[test]
    fn npcs_speak_among_themselves_the_language_of_the_player_around() {
        let person = |id: &str, x: f64, npc: bool, lang: Option<&str>| {
            let mut p = crate::world::state::PlayerState::new(id.into());
            p.position = Vec3 { x, y: 0.0, z: 0.0 };
            p.is_npc = npc;
            p.conversation_lang = lang.map(Into::into);
            p
        };
        let w = WorldView::new("self".into());
        w.apply(&crate::horizon::messages::GorcFrame {
            kind: crate::horizon::messages::GorcKind::ZoneEnter,
            channel: 0,
            object_id: "self".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: serde_json::json!({ "position": { "x": 0.0, "y": 0.0, "z": 0.0 } }),
        });
        let mut karl = person("karl", 2.0, true, None);
        karl.conversation = Some("Salut".into());
        karl.conversation_since = Some(Instant::now());
        w.players.insert("karl".into(), karl);
        let lang = || perceive(&w, Instant::now()).heard[0].lang.clone();
        assert_eq!(lang().as_deref(), Some("fr"), "nobody around");
        w.players.insert("far".into(), person("far", 30.0, false, Some("de")));
        w.players.insert("near".into(), person("near", 5.0, false, Some("en")));
        assert_eq!(lang().as_deref(), Some("en"));
    }

    #[test]
    fn a_line_said_to_someone_else_or_too_far_is_not_heard() {
        use crate::world::state::PlayerState;
        let w = WorldView::new("self".into());
        w.apply(&crate::horizon::messages::GorcFrame {
            kind: crate::horizon::messages::GorcKind::ZoneEnter,
            channel: 0,
            object_id: "self".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: serde_json::json!({ "position": { "x": 0.0, "y": 0.0, "z": 0.0 } }),
        });
        let heard = |x: f64, to: Option<&str>| {
            let mut p = PlayerState::new("alice".into());
            p.position.x = x;
            p.conversation = Some("Salut".into());
            p.conversation_since = Some(Instant::now());
            p.conversation_to = to.map(str::to_string);
            w.players.insert("alice".into(), p);
            let p = perceive(&w, Instant::now());
            (p.heard.first().map(|h| h.to_me), p.nearby.len())
        };
        assert_eq!(heard(5.0, Some("self")), (Some(true), 1));
        assert_eq!(heard(5.0, None), (Some(false), 1), "said to whoever is around");
        assert_eq!(heard(5.0, Some("karl")), (None, 1), "seen, but not spoken to");
        let aside = perceive(&w, Instant::now()).overheard;
        assert_eq!(aside.iter().map(|o| (o.from.as_str(), o.text.as_str())).collect::<Vec<_>>(), [("alice", "Salut")]);
        assert_eq!(heard(12.0, Some("karl")), (None, 1), "too far");
        assert!(perceive(&w, Instant::now()).overheard.is_empty());
        assert_eq!(heard(12.0, None), (None, 1));
        w.players.get_mut("alice").unwrap().shouted = true;
        let far = perceive(&w, Instant::now());
        assert!(far.heard.is_empty(), "everyone 25 m around does not answer a shout");
        assert_eq!(far.overheard.len(), 1, "but they know of it");
    }

    #[test]
    fn a_parleur_is_nobody_for_the_other_npcs() {
        let w = world();
        at(&w, "a", 1001.0);
        let mut p = w.players.get_mut("a").unwrap();
        (p.is_npc, p.name) = (true, Some("Parleur A".into()));
        drop(p);
        assert!(perceive(&w, Instant::now()).nearby.is_empty(), "« Bonjour, Parleur A »");
    }

    #[test]
    fn lists_players_in_range_nearest_first() {
        let w = world();
        at(&w, "far", 1030.0); // au-delà de la portée d'écoute (15 m)
        at(&w, "b", 1004.0);
        at(&w, "a", 1001.0);
        let p = perceive(&w, Instant::now());
        let ids: Vec<_> = p.nearby.iter().map(|n| n.uuid.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!((p.nearby[0].distance_m - 1.0).abs() < 1e-9);
    }

    #[test]
    fn perceives_nobody_without_a_self_position() {
        let w = WorldView::new("self".into());
        at(&w, "a", 1001.0);
        assert_eq!(perceive(&w, Instant::now()), Perception::default());
    }

    #[test]
    fn hears_recent_lines_of_nearby_players_only() {
        let w = world();
        at(&w, "near", 1002.0);
        at(&w, "far", 1020.0);
        say(&w, "near", "Bonjour");
        say(&w, "far", "Psst");
        let p = perceive(&w, Instant::now());
        assert_eq!(p.heard.len(), 1);
        assert_eq!(p.heard[0].uuid, "near");
        assert_eq!(p.heard[0].text, "Bonjour");
    }

    #[test]
    fn a_line_replicated_again_is_not_a_new_line() {
        let w = world();
        at(&w, "near", 1002.0);
        say(&w, "near", "Bonjour");
        let first = perceive(&w, Instant::now()).heard[0].at;
        std::thread::sleep(Duration::from_millis(5));
        // Le serveur renvoie la propriété à chaque mise à jour du joueur.
        say(&w, "near", "Bonjour");
        assert_eq!(perceive(&w, Instant::now()).heard[0].at, first, "même réplique, même instant");
        say(&w, "near", "Tu vends quoi ?");
        assert!(perceive(&w, Instant::now()).heard[0].at > first, "nouveau texte = nouvelle réplique");
        // Effacée puis redite à l'identique : c'est une nouvelle réplique.
        w.apply(&frame(GorcKind::UpdateProperty, "near", serde_json::json!({ "conversation": null })));
        assert!(perceive(&w, Instant::now()).heard.is_empty());
        std::thread::sleep(Duration::from_millis(5));
        say(&w, "near", "Tu vends quoi ?");
        assert_eq!(perceive(&w, Instant::now()).heard.len(), 1);
    }

    fn vehicle_at(w: &WorldView, id: &str, x: f64) {
        w.apply(&GorcFrame {
            kind: GorcKind::ZoneEnter,
            channel: 6,
            object_id: id.into(),
            object_type: "vehicle".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: serde_json::json!({"position": {"x": x, "y": 0.0, "z": 1000.0}}),
        });
    }

    #[test]
    fn sees_vehicles_nearest_first_and_offers_the_nearest_as_a_place() {
        let w = world();
        vehicle_at(&w, "far", 1400.0);
        vehicle_at(&w, "near", 1040.0);
        vehicle_at(&w, "too_far", 2000.0);
        let p = perceive(&w, Instant::now());
        let ids: Vec<_> = p.vehicles.iter().map(|v| v.uuid.as_str()).collect();
        assert_eq!(ids, ["near", "far"], "au-delà de 500 m : hors de portée");

        let spec: NpcSpec = serde_json::from_value(serde_json::json!({"uuid": "u"})).unwrap();
        let places = known_places(&spec, &NpcState::new(), &w, None);
        let v = places.iter().find(|p| p.id == "vehicle").expect("lieu vehicule");
        // Le PNJ est à x=1000, le véhicule à 1040 : il s'arrête 2 m avant lui.
        assert!((v.position.x - 1038.0).abs() < 1e-9, "{:?}", v.position);
        let text = render_situation("Karl", NpcStatus::Idle, &p, &places);
        assert!(text.contains("Véhicules en vue : 2") && text.contains("lieu `vehicule`"), "{text}");
    }

    #[test]
    fn says_so_when_no_vehicle_is_in_sight() {
        let w = world();
        let p = perceive(&w, Instant::now());
        let spec: NpcSpec = serde_json::from_value(serde_json::json!({"uuid": "u"})).unwrap();
        assert!(known_places(&spec, &NpcState::new(), &w, None).iter().all(|p| p.id != "vehicle"));
        assert!(render_situation("Karl", NpcStatus::Idle, &p, &[]).contains("aucun véhicule"));
    }

    #[test]
    fn stale_or_blank_lines_are_ignored() {
        let w = world();
        at(&w, "near", 1002.0);
        say(&w, "near", "Bonjour");
        let later = Instant::now() + HEARD_MAX_AGE + Duration::from_secs(1);
        assert!(perceive(&w, later).heard.is_empty());
        say(&w, "near", "   ");
        assert!(perceive(&w, Instant::now()).heard.is_empty());
    }

    #[test]
    fn caps_the_number_of_listed_players() {
        let w = world();
        for i in 0..9 {
            at(&w, &format!("p{i}"), 1001.0 + f64::from(i) * 0.1);
        }
        assert_eq!(perceive(&w, Instant::now()).nearby.len(), MAX_NEARBY);
    }

    #[test]
    fn known_places_come_from_the_roster_then_the_remembered_home() {
        let spec: NpcSpec = serde_json::from_value(serde_json::json!({
            "uuid": "u",
            "place_where_work": {"uuid": "depot", "position": {"x": 1.0, "y": 2.0, "z": 3.0}}
        }))
        .unwrap();
        let state = NpcState::new();
        let ids = |v: Vec<Place>| v.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(known_places(&spec, &state, &WorldView::new("self".into()), None)), ["work"]);

        state.set(crate::actions::go_to_place::HOME_POSITION_KEY, serde_json::json!({"x": 9.0, "y": 0.0, "z": 9.0}));
        state.set(crate::actions::go_to_place::HOME_PARENT_KEY, serde_json::json!("hab"));
        let places = known_places(&spec, &state, &WorldView::new("self".into()), None);
        assert_eq!(ids(places.clone()), ["work", "home"]);
        assert_eq!(places[1].frame, "hab");
    }

    #[test]
    fn situation_text_has_players_places_and_no_raw_control_chars() {
        let p = Perception {
            overheard: vec![],
            nearby: vec![NearbyPlayer {
                uuid: "u1".into(),
                name: Some("Al\nice\u{7}".into()),
                distance_m: 2.4,
                is_npc: false,
            }],
            heard: vec![],
            vehicles: vec![],
        };
        let places = vec![Place {
            id: "home".into(),
            desc: "ton domicile".into(),
            frame: String::new(),
            position: Vec3::default(),
        }];
        let s = render_situation("Karl", NpcStatus::AtWork, &p, &places);
        assert!(s.contains("Tu t'appelles Karl"));
        assert!(s.contains("- Al ice [u1] à 2 m"), "{s}");
        assert!(s.contains("- home : ton domicile"), "{s}");
        let none = render_situation("Karl", NpcStatus::Idle, &Perception::default(), &[]);
        assert!(none.contains("Personne n'est près de toi."));
    }
}
