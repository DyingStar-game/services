//! What a remote NPC perceives: a filtered, incremental view of its world.
//! The gateway sends only people nearby and the frames their positions are
//! expressed in; the client rebuilds a [`WorldView`] from it.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::{
    horizon::messages::{GorcFrame, GorcKind, Vec3},
    world::{
        alarm,
        state::{ObjectState, PlayerState, Voice},
        view::WorldView,
    },
};

/// People further than this are not perceived.
pub const RADIUS_M: f64 = 60.0;
/// Vehicles, for an NPC granted them.
const VEHICLE_RADIUS_M: f64 = 200.0;
const MAX_VEHICLES: usize = 8;
/// What a client needs of a vehicle: to board it and know its state.
const VEHICLE_PROPS: [&str; 9] =
    ["scenename", "seats", "doors", "engine", "handbrake", "pilot_uuid", "speed", "steering", "velocity_local"];
/// Structures (buildings, depots, mine, village) are sent once, as far as the
/// landmarks the NPC may be told about.
pub const PLACE_RADIUS_M: f64 = 1_500.0;
const MAX_PLACES: usize = 160;
/// Not structures: people, vehicles, celestial frames, server state.
const NOT_PLACES: [&str; 6] = ["player", "GorcPlayer", "vehicle", "planet", "star", "serverinfo"];
/// Street furniture: neither a landmark nor worth the bytes.
const SMALL_PROPS: [&str; 2] = ["/props/furniture/", "/urban/streets/"];
/// What a client needs of a structure: what it is, its name and its size.
/// `alarm`: a village's storm siren, which everyone there hears.
const PLACE_PROPS: [&str; 9] =
    ["scenename", "name", "type", "population", "radius_m", "size", "available", "total", alarm::PROP];
/// A delta is cut under this; what does not fit goes in the next one.
pub const DELTA_BUDGET: usize = 96 * 1024;
/// What an NPC sees of an object within reach (`RADIUS_M`), as a player there
/// would: the depot's zones and slots, its reception, what a box holds, what a
/// kiosk spawns. The same for every client.
const NEAR_PROPS: [&str; 9] = [
    "pnj_zones",
    "pnj_box_temp_zones",
    "shelf_cargo_temp_zone",
    "shelf_slots_occupied",
    "reception_players",
    "reception_owner",
    "object_data",
    "stock",
    "spawn_scene",
];
/// A property this large is left out.
const MAX_PROP: usize = 16 * 1024;
const TURNED: f64 = 0.02;
const MAX_PEOPLE: usize = 64;
const MAX_DEPTH: usize = 16;
/// Positions lost on the way are repeated reliably.
const SETTLE: Duration = Duration::from_secs(2);
const MOVED_M: f64 = 0.01;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub position: Vec3,
    pub parent: Option<String>,
    pub arrived: bool,
    /// Set by the game server while this NPC's body stands for a citizen of the background crowd (the `lent` player
    /// property: citizen, village, seed). Relayed as it came: the gateway reads nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lent: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: String,
    /// `player` for people, the object type for a frame of reference.
    pub kind: String,
    pub parent: Option<String>,
    pub position: Vec3,
    pub rotation: Vec3,
    pub name: Option<String>,
    pub is_npc: bool,
    pub said: Option<String>,
    pub said_ms_ago: u64,
    /// Changes with each line, even one with the same words.
    pub said_id: u64,
    /// The language of the line, who it is said to and how loud, when the game told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_voice: Option<Voice>,
    /// Vehicles only.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub props: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub seq: u64,
    pub me: Option<Me>,
    pub seen: Vec<Entity>,
    pub gone: Vec<String>,
}

/// Positions only; may be lost or arrive late.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub seq: u64,
    pub items: Vec<Moved>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    /// Empty: the NPC itself.
    pub id: String,
    pub parent: Option<String>,
    pub position: Vec3,
}

fn dist(a: Vec3, b: Vec3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

/// What is sent reliably when it changes (positions apart).
#[derive(Clone, PartialEq)]
struct Face {
    parent: Option<String>,
    name: Option<String>,
    is_npc: bool,
    said: Option<(String, Option<Instant>)>,
    props: Map<String, Value>,
}

struct Known {
    face: Face,
    reliable: Vec3,
    latest: Vec3,
    rotation: Vec3,
    said_id: u64,
}

/// Gateway side: tracks what the client has been told.
#[derive(Default)]
pub struct Tracker {
    vehicles: bool,
    /// Bytes left in the delta under way.
    budget: usize,
    seq: u64,
    me: Option<Me>,
    me_latest: Option<Vec3>,
    known: HashMap<String, Known>,
    settled: Option<Instant>,
    /// The line of each person that was within earshot: it stays heard once it was, whoever walks away.
    audible: HashMap<String, Instant>,
}

impl Tracker {
    pub fn new(vehicles: bool) -> Self {
        Self { vehicles, ..Default::default() }
    }

    /// What to send now: a reliable delta and a lossy motion. The caller must
    /// deliver the delta, or drop the channel.
    pub fn step(&mut self, world: &WorldView, now: Instant) -> (Option<Delta>, Option<Motion>) {
        let settle = self.settled.is_none_or(|t| now.duration_since(t) >= SETTLE);
        if settle {
            self.settled = Some(now);
        }
        self.seq += 1;
        self.budget = DELTA_BUDGET;
        let mut delta = Delta { seq: self.seq, ..Default::default() };
        let mut items = Vec::new();

        if let Some(position) = world.my_position() {
            let lent = world.my_property("lent").filter(|v| !v.is_null() && v.as_str() != Some(""));
            let me = Me { position, parent: world.my_parent(), arrived: world.npc_arrived(), lent };
            let changed = self.me.as_ref().is_none_or(|m| {
                m.parent != me.parent
                    || m.arrived != me.arrived
                    || m.lent != me.lent
                    || (settle && dist(m.position, position) > MOVED_M)
            });
            if changed {
                delta.me = Some(me.clone());
                self.me = Some(me);
                self.me_latest = Some(position);
            } else if self.me_latest.is_none_or(|p| dist(p, position) > MOVED_M) {
                items.push(Moved { id: String::new(), parent: me.parent, position });
                self.me_latest = Some(position);
            }
        }

        let (people, frames, places) = visible(world, self.vehicles);
        let mut present = HashSet::new();
        for (d, mut p) in people {
            self.keep_if_heard(d, &mut p);
            let face = Face {
                parent: p.parent_id.clone(),
                name: p.name.clone(),
                is_npc: p.is_npc,
                said: p.conversation.clone().map(|c| (c, p.conversation_since)),
                props: Map::new(),
            };
            self.tell(&p.uuid.clone(), face, (p.position, p.rotation), settle, true, &mut delta, &mut items, || {
                Entity {
                    id: p.uuid.clone(),
                    kind: "player".into(),
                    parent: p.parent_id.clone(),
                    position: p.position,
                    rotation: p.rotation,
                    name: p.name.clone(),
                    is_npc: p.is_npc,
                    said: p.conversation.clone(),
                    said_ms_ago: p
                        .conversation_since
                        .map(|t| now.saturating_duration_since(t).as_millis() as u64)
                        .unwrap_or(0),
                    said_id: 0,
                    said_lang: p.conversation_lang.clone().filter(|_| p.conversation.is_some()),
                    said_to: p.conversation_to.clone().filter(|_| p.conversation.is_some()),
                    said_voice: p.conversation_voice.filter(|_| p.conversation.is_some()),
                    props: Map::new(),
                }
            });
            present.insert(p.uuid);
        }
        for o in frames {
            let vehicle = self.vehicles && o.object_type == "vehicle";
            let mut props = Map::new();
            if vehicle {
                props.extend(VEHICLE_PROPS.iter().filter_map(|k| Some((k.to_string(), o.props.get(*k)?.clone()))));
            } else if is_place(&o) {
                props = place_props(&o);
            }
            let face =
                Face { parent: o.parent_id.clone(), name: None, is_npc: false, said: None, props: props.clone() };
            self.tell(&o.uuid.clone(), face, (o.position, o.rotation), settle, vehicle, &mut delta, &mut items, || {
                Entity {
                    id: o.uuid.clone(),
                    kind: o.object_type.clone(),
                    parent: o.parent_id.clone(),
                    position: o.position,
                    rotation: o.rotation,
                    name: None,
                    is_npc: false,
                    said: None,
                    said_ms_ago: 0,
                    said_id: 0,
                    said_lang: None,
                    said_to: None,
                    said_voice: None,
                    props,
                }
            });
            present.insert(o.uuid);
        }
        for (d, o) in places {
            if present.contains(&o.uuid) {
                continue;
            }
            let mut props = place_props(&o);
            if d <= RADIUS_M {
                props.extend(near_props(&o));
            }
            let face =
                Face { parent: o.parent_id.clone(), name: None, is_npc: false, said: None, props: props.clone() };
            self.tell(&o.uuid.clone(), face, (o.position, o.rotation), settle, false, &mut delta, &mut items, || {
                Entity {
                    id: o.uuid.clone(),
                    kind: o.object_type.clone(),
                    parent: o.parent_id.clone(),
                    position: o.position,
                    rotation: o.rotation,
                    name: None,
                    is_npc: false,
                    said: None,
                    said_ms_ago: 0,
                    said_id: 0,
                    said_lang: None,
                    said_to: None,
                    said_voice: None,
                    props,
                }
            });
            present.insert(o.uuid);
        }
        self.known.retain(|id, _| {
            let keep = present.contains(id);
            if !keep {
                delta.gone.push(id.clone());
            }
            keep
        });
        self.audible.retain(|id, _| present.contains(id));

        let quiet = delta.me.is_none() && delta.seen.is_empty() && delta.gone.is_empty();
        let motion = (!items.is_empty()).then_some(Motion { seq: self.seq, items });
        ((!quiet).then_some(delta), motion)
    }

    /// A line said too far for its loudness is not told.
    fn keep_if_heard(&mut self, distance: f64, p: &mut PlayerState) {
        match p.conversation_since.filter(|_| p.conversation.is_some()) {
            Some(at) if distance <= p.voice_range_m() || self.audible.get(&p.uuid) == Some(&at) => {
                self.audible.insert(p.uuid.clone(), at);
            }
            Some(_) => {
                p.conversation = None;
                p.conversation_since = None;
            }
            None => {
                self.audible.remove(&p.uuid);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tell(
        &mut self,
        id: &str,
        face: Face,
        (position, rotation): (Vec3, Vec3),
        settle: bool,
        live: bool,
        delta: &mut Delta,
        items: &mut Vec<Moved>,
        entity: impl FnOnce() -> Entity,
    ) {
        let parent = face.parent.clone();
        match self.known.get_mut(id) {
            Some(k)
                if k.face == face
                    && !(settle && (dist(k.reliable, position) > MOVED_M || dist(k.rotation, rotation) > TURNED)) =>
            {
                if live && dist(k.latest, position) > MOVED_M {
                    k.latest = position;
                    items.push(Moved { id: id.into(), parent, position });
                }
            }
            _ => {
                let said_id = match self.known.get(id) {
                    Some(k) if k.face.said == face.said => k.said_id,
                    _ => self.seq,
                };
                let e = Entity { said_id, ..entity() };
                // Too much for this delta: the next step sends it (it stays
                // unknown meanwhile, so it is not reported gone either).
                let size = serde_json::to_vec(&e).map_or(usize::MAX, |b| b.len());
                if size > self.budget && !delta.seen.is_empty() {
                    return;
                }
                self.budget = self.budget.saturating_sub(size);
                self.known.insert(id.into(), Known { face, reliable: position, latest: position, rotation, said_id });
                delta.seen.push(e);
            }
        }
    }
}

/// A structure, as opposed to a person, a vehicle or a frame of reference.
fn is_place(o: &ObjectState) -> bool {
    !NOT_PLACES.contains(&o.object_type.as_str())
        && !o.scenename.as_deref().is_some_and(|s| SMALL_PROPS.iter().any(|p| s.contains(p)))
}

/// The properties of a structure a client gets, and its footprint (half sizes
/// and heading of the pad the terrain was levelled for), when known.
fn place_props(o: &ObjectState) -> Map<String, Value> {
    let mut props: Map<String, Value> =
        PLACE_PROPS.iter().filter_map(|k| Some((k.to_string(), o.props.get(*k)?.clone()))).collect();
    let pad = o
        .props
        .get("terrain_settled")
        .and_then(|t| t.get("pads"))
        .and_then(Value::as_object)
        .and_then(|pads| pads.values().next());
    if let Some(pad) = pad {
        let f: Map<String, Value> =
            ["hx", "hy", "yaw"].iter().filter_map(|k| Some((k.to_string(), pad.get(*k)?.clone()))).collect();
        if f.len() == 3 {
            props.insert("footprint".into(), Value::Object(f));
        }
    }
    props
}

/// The gameplay properties of an object within reach (`NEAR_PROPS`), a huge one aside.
fn near_props(o: &ObjectState) -> Map<String, Value> {
    NEAR_PROPS
        .iter()
        .filter_map(|k| Some((k.to_string(), o.props.get(*k)?.clone())))
        .filter(|(_, v)| serde_json::to_vec(v).is_ok_and(|b| b.len() <= MAX_PROP))
        .collect()
}

/// People nearby, nearest first, the frames needed to place them, and the
/// structures around with their distance.
#[allow(clippy::type_complexity)]
fn visible(world: &WorldView, vehicles: bool) -> (Vec<(f64, PlayerState)>, Vec<ObjectState>, Vec<(f64, ObjectState)>) {
    let Some(here) = world.my_position() else { return Default::default() };
    let my_frame = world.my_frame();
    let here_global = world.my_global_position();
    let mut people: Vec<(f64, PlayerState)> = world
        .players
        .iter()
        .filter_map(|p| {
            let d = if p.parent_id == my_frame {
                dist(here, p.position)
            } else {
                dist(here_global?, world.resolve_global(p.position, p.parent_id.as_deref())?)
            };
            (d <= RADIUS_M).then(|| (d, p.value().clone()))
        })
        .collect();
    people.sort_by(|a, b| a.0.total_cmp(&b.0));
    people.truncate(MAX_PEOPLE);

    let mut frames: HashMap<String, ObjectState> = HashMap::new();
    let mut parked: Vec<(f64, ObjectState)> = Vec::new();
    if let (true, Some(me)) = (vehicles, here_global) {
        for o in world.objects.iter().filter(|o| o.object_type == "vehicle") {
            let Some(g) = world.resolve_global(o.position, o.parent_id.as_deref()) else { continue };
            let d = dist(me, g);
            if d <= VEHICLE_RADIUS_M {
                parked.push((d, o.value().clone()));
            }
        }
        parked.sort_by(|a, b| a.0.total_cmp(&b.0));
        parked.truncate(MAX_VEHICLES);
    }
    let mut places: Vec<(f64, ObjectState)> = Vec::new();
    if let Some(me) = here_global {
        for o in world.objects.iter().filter(|o| is_place(o)) {
            let Some(g) = world.resolve_global(o.position, o.parent_id.as_deref()) else { continue };
            let d = dist(me, g);
            let village = o.object_type == alarm::VILLAGE;
            if d <= PLACE_RADIUS_M || (village && d <= alarm::reach_m(&o)) {
                places.push((d, o.value().clone()));
            }
        }
        // Villages first: the one the NPC is in may have its centre further than all the buildings around.
        places.sort_by(|a, b| {
            let rank = |o: &ObjectState| o.object_type != alarm::VILLAGE;
            rank(&a.1).cmp(&rank(&b.1)).then(a.0.total_cmp(&b.0))
        });
        places.truncate(MAX_PLACES);
    }
    let starts: Vec<Option<String>> = people
        .iter()
        .map(|(_, p)| p.parent_id.clone())
        .chain(parked.iter().map(|(_, o)| Some(o.uuid.clone())))
        .chain(places.iter().map(|(_, o)| o.parent_id.clone()))
        .chain([my_frame, world.my_parent()])
        .collect();
    for start in starts {
        let mut cursor = start;
        for _ in 0..MAX_DEPTH {
            let Some(id) = cursor.filter(|c| !c.is_empty() && !frames.contains_key(c)) else { break };
            let Some(o) = world.objects.get(&id).map(|o| o.value().clone()) else { break };
            cursor = o.parent_id.clone();
            frames.insert(id, o);
        }
    }
    (people, frames.into_values().collect(), places)
}

/// Client side: rebuilds the world.
#[derive(Default)]
pub struct Mirror {
    /// Newest sequence applied per entity, so a late motion changes nothing.
    seq: HashMap<String, u64>,
    /// Last line heard from each person.
    said: HashMap<String, u64>,
}

impl Mirror {
    pub fn delta(&mut self, world: &WorldView, d: Delta) {
        let now = Instant::now();
        if let Some(me) = d.me {
            self.seq.insert(String::new(), d.seq);
            apply_me(world, &me.position, me.parent.as_deref());
            if me.arrived {
                world.apply(&self_frame(world, json!({ "npc_arrived": true })));
            } else {
                world.clear_arrived();
            }
            match me.lent {
                Some(lent) => {
                    world.apply(&self_frame(world, json!({ "lent": lent })));
                }
                None => world.forget_my_property("lent"),
            }
        }
        for e in d.seen {
            self.seq.insert(e.id.clone(), d.seq);
            if e.kind != "player" {
                let mut o = ObjectState::new(e.id.clone(), e.kind);
                o.parent_id = e.parent;
                o.position = e.position;
                o.rotation = e.rotation;
                o.scenename = e.props.get("scenename").and_then(|s| s.as_str()).map(str::to_string);
                o.props = e.props;
                world.objects.insert(e.id, o);
                continue;
            }
            let since = now.checked_sub(Duration::from_millis(e.said_ms_ago)).unwrap_or(now);
            let mut p = world.players.entry(e.id.clone()).or_insert_with(|| PlayerState::new(e.id.clone()));
            // A position repeated is not a line repeated.
            if self.said.insert(e.id, e.said_id) != Some(e.said_id) {
                p.conversation_since = e.said.as_ref().map(|_| since);
                p.conversation_at = p.conversation_since;
                p.conversation = e.said;
                p.conversation_lang = e.said_lang;
                p.conversation_to = e.said_to;
                p.conversation_voice = e.said_voice;
            }
            p.parent_id = e.parent;
            p.position = e.position;
            p.rotation = e.rotation;
            p.name = e.name;
            p.is_npc = e.is_npc;
            p.last_seen = now;
        }
        for id in d.gone {
            self.seq.remove(&id);
            self.said.remove(&id);
            world.players.remove(&id);
            world.objects.remove(&id);
        }
    }

    pub fn motion(&mut self, world: &WorldView, m: Motion) {
        for i in m.items {
            match self.seq.get_mut(&i.id) {
                Some(s) if *s < m.seq => *s = m.seq,
                // Unknown (gone) or older than what we have.
                _ => continue,
            }
            if i.id.is_empty() {
                apply_me(world, &i.position, i.parent.as_deref());
            } else if let Some(mut p) = world.players.get_mut(&i.id) {
                p.position = i.position;
                p.parent_id = i.parent;
                p.last_seen = Instant::now();
            } else if let Some(mut o) = world.objects.get_mut(&i.id) {
                o.position = i.position;
                o.parent_id = i.parent;
            }
        }
    }
}

fn apply_me(world: &WorldView, position: &Vec3, parent: Option<&str>) {
    world.apply(&self_frame(world, json!({ "position": position, "parent_id": parent.unwrap_or("") })));
}

fn self_frame(world: &WorldView, data: serde_json::Value) -> GorcFrame {
    GorcFrame {
        kind: GorcKind::UpdateProperty,
        channel: 0,
        object_id: world.my_uuid.clone(),
        object_type: "player".into(),
        player_id: None,
        timestamp: None,
        sub_event: None,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64) -> Vec3 {
        Vec3 { x, y: 0.0, z: 0.0 }
    }

    fn world() -> WorldView {
        let w = WorldView::new("me".into());
        apply_me(&w, &at(0.0), Some("house"));
        let mut h = ObjectState::new("house".into(), "building".into());
        h.position = at(1000.0);
        w.objects.insert("house".into(), h);
        for (id, x) in [("near", 5.0), ("far", 500.0)] {
            let mut p = PlayerState::new(id.into());
            p.parent_id = Some("house".into());
            p.position = at(x);
            w.players.insert(id.into(), p);
        }
        w
    }

    #[test]
    fn a_lent_body_tells_its_client_who_it_stands_for_and_when_it_is_over() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert_eq!(c.my_property("lent"), None);
        // The game server lends the body to a citizen of the crowd.
        w.apply(&self_frame(&w, json!({ "lent": { "c": 17, "v": "village-1", "s": 4242 } })));
        let delta = t.step(&w, now).0.expect("a change is sent");
        assert_eq!(
            delta.me.as_ref().and_then(|me| me.lent.clone()),
            Some(json!({ "c": 17, "v": "village-1", "s": 4242 }))
        );
        m.delta(&c, delta);
        assert_eq!(c.my_property("lent"), Some(json!({ "c": 17, "v": "village-1", "s": 4242 })));
        // Nothing new: nothing sent.
        assert!(t.step(&w, now).0.is_none());
        // Handed back (null): the client forgets it.
        w.apply(&self_frame(&w, json!({ "lent": null })));
        m.delta(&c, t.step(&w, now).0.expect("the end is sent"));
        assert_eq!(c.my_property("lent"), None);
    }

    fn says(w: &WorldView, id: &str, x: f64, text: &str, to: Option<&str>, voice: &str) {
        w.apply(&GorcFrame {
            kind: GorcKind::UpdateProperty,
            channel: 3,
            object_id: id.into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({ "conversation": text, "conversation_lang": "fr", "conversation_to": to.unwrap_or(""),
                "conversation_voice": voice }),
        });
        w.players.get_mut(id).unwrap().position = at(x);
    }

    #[test]
    fn a_line_travels_with_its_addressee_its_language_and_its_loudness() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        says(&w, "near", 5.0, "Salut", Some("me"), "say");
        m.delta(&c, t.step(&w, Instant::now()).0.unwrap());
        let p = c.players.get("near").unwrap().value().clone();
        assert_eq!((p.conversation.as_deref(), p.conversation_lang.as_deref()), (Some("Salut"), Some("fr")));
        assert_eq!((p.conversation_to.as_deref(), p.conversation_voice), (Some("me"), Some(Voice::Say)));
        assert!(p.speaks_to("me") && !p.speaks_to("other"));
    }

    #[test]
    fn a_line_is_told_within_earshot_only_and_once_heard_stays_the_same_line() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        let now = Instant::now();
        let heard = |c: &WorldView| c.players.get("near").unwrap().conversation.clone();
        says(&w, "near", 5.0, "psst", None, "whisper");
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert_eq!(heard(&c), None, "whispered 5 m away");
        w.players.get_mut("near").unwrap().position = at(2.0);
        m.delta(&c, t.step(&w, now).0.expect("now within earshot"));
        assert_eq!(heard(&c).as_deref(), Some("psst"));
        let since = c.players.get("near").unwrap().conversation_since;
        w.players.get_mut("near").unwrap().position = at(6.0);
        if let Some(d) = t.step(&w, now).0 {
            m.delta(&c, d);
        }
        assert_eq!(heard(&c).as_deref(), Some("psst"), "walking away does not unsay it");
        assert_eq!(c.players.get("near").unwrap().conversation_since, since, "nor says it again");
        says(&w, "near", 20.0, "Au secours !", None, "shout");
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert_eq!(heard(&c).as_deref(), Some("Au secours !"), "a shout carries 25 m");
    }

    #[test]
    fn only_what_is_near_is_sent_and_only_once() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert!(c.players.contains_key("near") && !c.players.contains_key("far"));
        assert_eq!(c.my_global_position(), w.my_global_position());
        assert_eq!(t.step(&w, now), (None, None), "nothing new");
        w.players.get_mut("near").unwrap().position = at(7.0);
        let (d, mo) = t.step(&w, now);
        assert!(d.is_none(), "a step is only motion");
        m.motion(&c, mo.unwrap());
        assert_eq!(c.players.get("near").unwrap().position, at(7.0));
        w.players.get_mut("near").unwrap().position = at(300.0);
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert!(c.players.is_empty(), "walked away");
    }

    #[test]
    fn vehicles_are_shown_to_those_granted_them_with_their_seats() {
        let w = world();
        let mut o = ObjectState::new("truck".into(), "vehicle".into());
        o.parent_id = Some("house".into());
        o.position = at(40.0);
        o.props.insert("seats".into(), json!({"seat_driver": "me"}));
        o.props.insert("cargo".into(), json!("secret"));
        w.objects.insert("truck".into(), o);
        let now = Instant::now();
        let (c, mut m) = (WorldView::new("me".into()), Mirror::default());
        m.delta(&c, Tracker::new(true).step(&w, now).0.unwrap());
        assert_eq!(c.seated_vehicle().as_deref(), Some("truck"));
        assert!(c.objects.get("truck").unwrap().props.get("cargo").is_none());
        w.objects.get_mut("truck").unwrap().props.insert("seats".into(), json!({"seat_driver": ""}));
        let c = WorldView::new("me".into());
        Mirror::default().delta(&c, Tracker::new(false).step(&w, now).0.unwrap());
        assert!(!c.objects.contains_key("truck"));
    }

    #[test]
    fn the_storm_alarm_of_its_village_reaches_every_npc() {
        let w = world();
        let mut v = ObjectState::new("village".into(), alarm::VILLAGE.into());
        // The edge of a large village: its centre is further than the structures sent.
        v.position = at(2_100.0);
        v.props.insert("radius_m".into(), json!(2_000.0));
        v.props.insert("alarm".into(), json!("off"));
        v.props.insert("alarm_since".into(), json!(12));
        v.props.insert("crowd_held".into(), json!("3,17"));
        w.objects.insert("village".into(), v);
        for i in 0..MAX_PLACES + 20 {
            let mut o = ObjectState::new(format!("b{i}"), "simple_building".into());
            o.position = at(10.0 + i as f64);
            w.objects.insert(format!("b{i}"), o);
        }
        let (c, mut m, mut t) = (WorldView::new("me".into()), Mirror::default(), Tracker::default());
        let mut now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        assert_eq!(alarm::here(&c), None);
        let seen = c.objects.get("village").expect("sent before the buildings").props.clone();
        assert!(seen.get("alarm_since").is_none() && seen.get("crowd_held").is_none(), "only what is used");
        for (state, heard) in
            [("warning", Some(alarm::Alarm::Warning)), ("during", Some(alarm::Alarm::During)), ("off", None)]
        {
            w.objects.get_mut("village").unwrap().props.insert("alarm".into(), json!(state));
            now += SETTLE;
            m.delta(&c, t.step(&w, now).0.expect("told when it changes"));
            assert_eq!(alarm::here(&c), heard, "{state}");
        }
    }

    #[test]
    fn structures_are_sent_once_and_their_gameplay_within_reach() {
        let w = world();
        let place = |id: &str, kind: &str, scene: &str, x: f64| {
            let mut o = ObjectState::new(id.into(), kind.into());
            o.parent_id = Some("house".into());
            o.position = at(x);
            o.scenename = Some(scene.into());
            o.props.insert("scenename".into(), json!(scene));
            o.props.insert(
                "terrain_settled".into(),
                json!({"pads": {"prop:x": {"hx": 4.3, "hy": 9.5, "yaw": -1.5, "lat": 1.0}}, "relief": "r"}),
            );
            o.props.insert("pnj_zones".into(), json!({"Reception": {}}));
            w.objects.insert(id.into(), o);
        };
        place("hall", "simple_building", "scenes/_universe/structures/buildings/civic/town_hall.tscn", 100.0);
        place("bollard", "simple_building", "scenes/_universe/structures/urban/streets/bollard_row_6m.tscn", 10.0);
        place("away", "simple_building", "scenes/_universe/structures/buildings/commerce/bar.tscn", 5_000.0);
        place("depot", "cargo_depot", "scenes/_universe/structures/depot/cargo_depot.tscn", 20.0);
        let (c, mut m, mut t) = (WorldView::new("me".into()), Mirror::default(), Tracker::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        let hall = c.objects.get("hall").expect("a building in range");
        assert_eq!(hall.scenename.as_deref(), Some("scenes/_universe/structures/buildings/civic/town_hall.tscn"));
        assert_eq!(hall.props.get("footprint"), Some(&json!({"hx": 4.3, "hy": 9.5, "yaw": -1.5})));
        assert!(hall.props.get("pnj_zones").is_none() && hall.props.get("terrain_settled").is_none());
        let depot = c.objects.get("depot").expect("a depot within reach");
        assert_eq!(depot.props.get("pnj_zones"), Some(&json!({"Reception": {}})), "within reach: its gameplay");
        assert!(depot.props.get("terrain_settled").is_none());
        assert!(!c.objects.contains_key("bollard") && !c.objects.contains_key("away"));
        assert_eq!(t.step(&w, now + SETTLE), (None, None), "static: sent once");
    }

    #[test]
    fn a_shelf_s_occupancy_reaches_the_client_and_follows_its_changes() {
        // What tells a depot's NPCs that a shelf is full (`shelf_slots_occupied`).
        let w = world();
        let shelf = |id: &str, x: f64, occupied: Value| {
            let mut o = ObjectState::new(id.into(), "shelf".into());
            o.parent_id = Some("house".into());
            o.position = at(x);
            o.scenename = Some("scenes/_universe/structures/depot/shelf.tscn".into());
            o.props.insert("scenename".into(), json!("scenes/_universe/structures/depot/shelf.tscn"));
            o.props.insert("shelf_slots_occupied".into(), occupied);
            w.objects.insert(id.into(), o);
        };
        shelf("near_shelf", 30.0, json!([true, false]));
        shelf("far_shelf", 400.0, json!([false, false]));
        let (c, mut m, mut t) = (WorldView::new("me".into()), Mirror::default(), Tracker::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        let seen = |id: &str| c.objects.get(id).and_then(|o| o.props.get("shelf_slots_occupied").cloned());
        assert_eq!(seen("near_shelf"), Some(json!([true, false])), "a shelf within reach tells its slots");
        assert_eq!(seen("far_shelf"), None, "too far to see inside");
        // The last slot is filled: the client is told, so it knows the shelf is full.
        w.objects.get_mut("near_shelf").unwrap().props.insert("shelf_slots_occupied".into(), json!([true, true]));
        m.delta(&c, t.step(&w, now).0.expect("the change is sent"));
        assert_eq!(seen("near_shelf"), Some(json!([true, true])));
    }

    #[test]
    fn a_lost_motion_is_repaired_and_a_late_one_ignored() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        w.players.get_mut("near").unwrap().position = at(8.0);
        let late = t.step(&w, now).1.unwrap();
        w.players.get_mut("near").unwrap().position = at(9.0);
        let (d, _) = t.step(&w, now + SETTLE);
        m.delta(&c, d.unwrap());
        m.motion(&c, late);
        assert_eq!(c.players.get("near").unwrap().position, at(9.0));
    }

    #[test]
    fn a_line_is_heard_once_and_the_arrival_gets_through() {
        let (w, c) = (world(), WorldView::new("me".into()));
        let (mut t, mut m) = (Tracker::default(), Mirror::default());
        let now = Instant::now();
        m.delta(&c, t.step(&w, now).0.unwrap());
        {
            let mut p = w.players.get_mut("near").unwrap();
            p.conversation = Some("salut".into());
            p.conversation_since = Some(now);
        }
        w.apply(&self_frame(&w, json!({ "npc_arrived": true })));
        m.delta(&c, t.step(&w, now).0.unwrap());
        let heard = c.players.get("near").unwrap().conversation_since;
        assert!(c.npc_arrived() && heard.is_some());
        w.players.get_mut("near").unwrap().position = at(6.0);
        m.delta(&c, t.step(&w, now + SETTLE).0.unwrap());
        assert_eq!(c.players.get("near").unwrap().conversation_since, heard, "same line");
        w.clear_arrived();
        m.delta(&c, t.step(&w, now + SETTLE).0.unwrap());
        assert!(!c.npc_arrived());
    }
}
