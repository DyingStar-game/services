use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::horizon::messages::Vec3;

/// How loud a line is said. The game server decides it and hides nothing: the ranges are the game's
/// (`SayMessage.VOICE_RANGE_M`), to be kept the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    Whisper,
    Say,
    Shout,
}

/// How far a line carries when the game does not say how loud it is (an older game server).
pub const UNKNOWN_VOICE_RANGE_M: f64 = 15.0;

impl Voice {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "whisper" => Some(Self::Whisper),
            "say" => Some(Self::Say),
            "shout" => Some(Self::Shout),
            _ => None,
        }
    }

    pub fn range_m(self) -> f64 {
        match self {
            Self::Whisper => 3.0,
            Self::Say => 8.0,
            Self::Shout => 25.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlayerState {
    pub uuid: String,
    /// Display name Horizon replicates on channel 0. `None` until a frame
    /// carrying it arrives.
    pub name: Option<String>,
    pub parent_id: Option<String>,
    pub position: Vec3,
    pub rotation: Vec3,
    /// Latest line this entity is "saying" — the replicated `conversation`
    /// property (see the depot reception negotiation). `None` once the speaker
    /// clears it. Lets an NPC HEAR a nearby peer (players and other NPCs alike),
    /// which is otherwise impossible: dialog is outbound-only.
    pub conversation: Option<String>,
    /// When [`conversation`](Self::conversation) was last set, so a listener can
    /// ignore stale lines.
    pub conversation_at: Option<Instant>,
    /// Quand le **texte** de `conversation` a changé pour la dernière fois.
    /// Le serveur renvoie la propriété à chaque mise à jour du joueur : `conversation_at`
    /// est donc rafraîchi sans cesse, alors que celui-ci ne bouge que pour une
    /// nouvelle réplique (clé de déduplication de `llm_turn`).
    pub conversation_since: Option<Instant>,
    /// The language of that line, sent by the game client with it (`conversation_lang`, « fr », « en »…):
    /// a hint to answer in, absent for an NPC or an older client.
    pub conversation_lang: Option<String>,
    /// Who that line was said to (`conversation_to`, a player or NPC id); `None`: to whoever is around.
    pub conversation_to: Option<String>,
    /// How loud it was said (`conversation_voice`), which sets how far it carries.
    pub conversation_voice: Option<Voice>,
    /// Propriété répliquée `is_npc` : un PNJ (compte du service `npc`) et non une personne.
    /// Faux tant que Horizon ne l'a pas annoncée.
    pub is_npc: bool,
    pub last_seen: Instant,
}

impl PlayerState {
    pub fn new(uuid: String) -> Self {
        Self {
            uuid,
            name: None,
            parent_id: None,
            position: Vec3::default(),
            rotation: Vec3::default(),
            conversation: None,
            conversation_at: None,
            conversation_since: None,
            conversation_lang: None,
            conversation_to: None,
            conversation_voice: None,
            is_npc: false,
            last_seen: Instant::now(),
        }
    }

    /// The line it says is for `who`: said to them, or to nobody in particular.
    pub fn speaks_to(&self, who: &str) -> bool {
        self.conversation_to.as_deref().is_none_or(|to| to == who)
    }

    /// How far (m) its line carries.
    pub fn voice_range_m(&self) -> f64 {
        self.conversation_voice.map_or(UNKNOWN_VOICE_RANGE_M, Voice::range_m)
    }
}

#[derive(Debug, Clone)]
pub struct ObjectState {
    pub uuid: String,
    pub object_type: String,
    pub parent_id: Option<String>,
    pub position: Vec3,
    pub rotation: Vec3,
    /// Latest value of every replicated property, merged across frames: each
    /// frame's keys overwrite, so the newest frame wins for the keys it
    /// carries. (This used to be stored per channel, but the same key can
    /// arrive on several channels — the zone-enter snapshot AND a live
    /// update — and a per-channel lookup let whichever channel iterated
    /// first shadow the fresh value with the stale one, forever.)
    pub props: serde_json::Map<String, Value>,
    /// When each property last took a NEW value — not when it was last
    /// replicated. Lets an action ask "how long has the counter been holding
    /// this box?" without polling state of its own, and stays accurate while
    /// the NPC is busy, since the session loop keeps applying frames.
    pub props_changed_at: HashMap<String, Instant>,
    pub scenename: Option<String>,
    pub last_seen: Instant,
}

impl ObjectState {
    pub fn new(uuid: String, object_type: String) -> Self {
        Self {
            uuid,
            object_type,
            parent_id: None,
            position: Vec3::default(),
            rotation: Vec3::default(),
            props: serde_json::Map::new(),
            props_changed_at: HashMap::new(),
            scenename: None,
            last_seen: Instant::now(),
        }
    }

    /// Latest replicated value of `key`, whichever frame carried it last.
    pub fn property(&self, key: &str) -> Option<&Value> {
        self.props.get(key)
    }

    /// How long `key` has held its current value. `None` when the property has
    /// never been replicated.
    pub fn property_age(&self, key: &str) -> Option<Duration> {
        self.props_changed_at.get(key).map(|t| t.elapsed())
    }
}

/// Extract `{position:{x,y,z}}` from a JSON value if present.
pub fn parse_vec3(v: &Value, key: &str) -> Option<Vec3> {
    let o = v.get(key)?.as_object()?;
    Some(Vec3 {
        x: o.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0),
        y: o.get("y").and_then(|y| y.as_f64()).unwrap_or(0.0),
        z: o.get("z").and_then(|z| z.as_f64()).unwrap_or(0.0),
    })
}
