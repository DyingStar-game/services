//! An NPC definition (`NPC_CLIENT.md` §5): data, never code, no secrets.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::routine::{Timetable, PLACE_ACTIONS};
use crate::{
    error::{NpcError, Result},
    llm::{geography, LlmConfig, ToolKind},
    npc::spec::{NpcSpec, PlaceWhereWork, TakeAWalkConfig, TimingOverride},
};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_BYTES: usize = 64 * 1024;
const MAX_NAME: usize = 64;
const MAX_PERSONA: usize = 4000;

/// What a client may run (§4.1); the rest stays with the service.
pub const ACTIONS: [&str; 6] =
    ["llm_turn", "detect_player_and_greet", "go_home", "going_to_work", "follow_player", "take_a_walk"];
/// The place each of these actions goes to; without it, the action has nowhere to go.
const NEEDS_PLACE: [(&str, &str); 1] = [("going_to_work", "work_place")];
/// Economy tools are never offered to a player's NPC.
pub const RESERVED_TOOLS: [&str; 3] = ["pay", "wallet", "social_status"];

/// A place: a kind of building the NPC goes to the nearest of (`canteen`,
/// `depot`…, see [`geography::place_names`]), or a fixed point in a frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Spot {
    Named(String),
    Fixed(PlaceWhereWork),
}

impl Spot {
    pub fn fixed(&self) -> Option<&PlaceWhereWork> {
        match self {
            Self::Fixed(p) => Some(p),
            Self::Named(_) => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub format_version: u32,
    /// The NPC this definition is for, by id or by its name in the game, one
    /// its token holds already (claimed from another client, say). Absent: the
    /// client declares its NPCs itself (`count`).
    #[serde(default)]
    pub npc: Option<String>,
    /// How many NPCs the client keeps for this definition when `npc` is absent:
    /// one by default, declared under `name`; more get names of their own, or
    /// numbered ones (`numbered`).
    #[serde(default)]
    pub count: Option<u32>,
    /// Its NPCs are declared as `name` and a letter each (`Parleur A`, `Parleur B`…):
    /// the game knows some of them by the start of their name.
    #[serde(default)]
    pub numbered: bool,
    pub name: String,
    pub action_profile: Vec<String>,
    /// What it looks like: a look as the game writes it (`CharacterAppearance.encode`). Without it, one that
    /// suits its name and role (`client::looks`).
    #[serde(default)]
    pub appearance: Option<String>,
    /// Without it, where the NPC appeared.
    #[serde(default)]
    pub home: Option<Spot>,
    #[serde(default)]
    pub work_place: Option<Spot>,
    /// When to do what. Without it, any action at any hour.
    #[serde(default)]
    pub schedule: Option<Timetable>,
    /// A mind (`config/minds/<name>.yaml`): it decides, the action profile
    /// only lends it the dialogue (`docs/NPC_CERVEAU.md`).
    #[serde(default)]
    pub mind: Option<String>,
    /// Its dialogue trees (`config/dialogues/<id>.yaml`), beside its mind's.
    #[serde(default)]
    pub dialogues: Vec<String>,
    /// The subjects it does not talk about, and what it says instead: written lines, played first and with no model.
    #[serde(default)]
    pub dodges: Vec<super::portrait::Dodge>,
    /// For the narration only: goes neither to a model nor to a player.
    #[serde(default)]
    pub backstage: Option<super::portrait::Backstage>,
    /// How its story goes with a player, step by step.
    #[serde(default)]
    pub arc: Vec<crate::dialogue::story::StageDef>,
    /// Its family, friends and rivals in its village.
    #[serde(default)]
    pub ties: Vec<super::ties::Written>,
    /// Its personality, 0..1, over what its mind would draw (`sociable: 0.9`).
    #[serde(default)]
    pub traits: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub take_a_walk: Option<TakeAWalkConfig>,
    #[serde(default)]
    pub action_timing: HashMap<String, TimingOverride>,
    /// Drive the autonomous behaviours with the goal planner, on this machine.
    #[serde(default)]
    pub goap: bool,
    #[serde(default)]
    pub llm: Option<LlmConfig>,
    /// Its key: its file's name (`config/client/<key>.yaml`) or its name in the studio.
    /// What its declared NPCs are kept under; not written in it.
    #[serde(skip)]
    pub file: String,
    /// The citizen of the crowd it is for good (`client::settlers`); not written in it.
    #[serde(skip)]
    pub citizen: Option<super::citizen::Lent>,
    /// That citizen is a character of the village (`client::settlers::characters`); not written in it.
    #[serde(skip)]
    pub character: bool,
    /// The office it holds, for the portraits (`client::portrait`); not written in it.
    #[serde(skip)]
    pub post: Option<super::portrait::Post>,
}

impl Definition {
    /// What its declared NPCs are kept under: its file's name, else its name in game.
    pub fn key(&self) -> &str {
        if self.file.is_empty() {
            &self.name
        } else {
            &self.file
        }
    }

    /// The NPCs declared under `key` are its own: under its key, or under its name in game
    /// (as they were kept before keys).
    pub fn owns(&self, key: &str) -> bool {
        key == self.key() || key == self.name
    }

    /// Parsed, with its key.
    pub fn parse_as(yaml: &str, file: &str) -> Result<Self> {
        let mut d = Self::parse(yaml)?;
        d.file = file.to_string();
        Ok(d)
    }

    pub fn parse(yaml: &str) -> Result<Self> {
        if yaml.len() > MAX_BYTES {
            return Err(NpcError::BadRequest(format!("definition larger than {MAX_BYTES} bytes")));
        }
        // The version first: a newer format fails on it, not on an unknown field.
        #[derive(Deserialize)]
        struct Version {
            format_version: u32,
        }
        let v: Version = serde_yaml::from_str(yaml)?;
        if v.format_version != FORMAT_VERSION {
            return Err(NpcError::BadRequest(format!(
                "format_version {} is not supported (this client reads {FORMAT_VERSION})",
                v.format_version
            )));
        }
        let d: Self = serde_yaml::from_str(yaml)?;
        d.validate()?;
        Ok(d)
    }

    fn validate(&self) -> Result<()> {
        let bad = |m: String| Err(NpcError::BadRequest(m));
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return bad(format!("name must be 1..={MAX_NAME} characters"));
        }
        if self.npc.is_some() && self.count.is_some() {
            return bad("npc and count: one NPC named, or several declared, not both".into());
        }
        if self.count.is_some_and(|c| !(1..=crate::db::gateway_tokens::MAX_NPCS as u32).contains(&c)) {
            return bad(format!("count must be within 1..={}", crate::db::gateway_tokens::MAX_NPCS));
        }
        if self.numbered && (self.npc.is_some() || name.contains(' ')) {
            return bad("numbered: for declared NPCs, under a name of one word".into());
        }
        super::portrait::check_dodges(&self.dodges)?;
        super::ties::check(&self.ties)?;
        crate::dialogue::story::check(&self.arc)?;
        for a in &self.action_profile {
            if !ACTIONS.contains(&a.as_str()) {
                return bad(format!("action '{a}' is not available in the client (one of: {})", ACTIONS.join(", ")));
            }
        }
        for a in self.action_timing.keys() {
            if !self.action_profile.contains(a) {
                return bad(format!("action_timing names '{a}', absent from action_profile"));
            }
        }
        if self.appearance.as_ref().is_some_and(|a| {
            a.is_empty()
                || a.len() > crate::gateway::act::MAX_APPEARANCE
                || !a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        }) {
            return bad("appearance: a look as the game writes it (base64url)".into());
        }
        match &self.schedule {
            Some(t) => t.validate(&self.action_profile).map_err(NpcError::BadRequest)?,
            None => {
                if let Some(a) = self.action_profile.iter().find(|a| PLACE_ACTIONS.contains(&a.as_str())) {
                    return bad(format!("action '{a}' needs a `schedule`: it is done at given hours"));
                }
            }
        }
        for (field, spot) in self.spots() {
            if let Some(Spot::Named(n)) = spot {
                if !geography::place_names().any(|k| k == n) {
                    let known: Vec<&str> = geography::place_names().collect();
                    return bad(format!("{field}: unknown place '{n}' (one of: {})", known.join(", ")));
                }
            }
        }
        for (action, field) in NEEDS_PLACE {
            let set = self.spots().into_iter().any(|(f, s)| f == field && s.is_some());
            if self.action_profile.iter().any(|a| a == action) && !set {
                return bad(format!("action '{action}' needs a `{field}`"));
            }
        }
        if self.action_profile.iter().any(|a| a == "llm_turn") && self.llm.is_none() {
            return bad("llm_turn needs an `llm` block".into());
        }
        if let Some(l) = &self.llm {
            l.validate().map_err(|e| NpcError::BadRequest(e.to_string()))?;
            if let Some(t) = l.tools.iter().find(|t| RESERVED_TOOLS.contains(&t.as_str())) {
                return bad(format!("tool '{t}' is reserved to the service"));
            }
            // The game lets no NPC drive yet: the acts would be dropped.
            if let Some(t) = l.tools.iter().find(|t| ToolKind::VEHICLE.iter().any(|v| v.name() == t.as_str())) {
                return bad(format!("tool '{t}': NPCs do not drive in the game yet"));
            }
            if l.pay_max > 0 {
                return bad("pay_max is reserved to the service".into());
            }
            if l.persona.as_ref().is_some_and(|p| p.chars().count() > MAX_PERSONA) {
                return bad(format!("persona longer than {MAX_PERSONA} characters"));
            }
        }
        Ok(())
    }

    /// Each place of the definition, by field.
    pub fn spots(&self) -> [(&'static str, Option<&Spot>); 2] {
        [("home", self.home.as_ref()), ("work_place", self.work_place.as_ref())]
    }

    /// Places named rather than fixed: found in game by the brain.
    pub fn named_spots(&self) -> Vec<(&'static str, String)> {
        self.spots()
            .into_iter()
            .filter_map(|(f, s)| match s? {
                Spot::Named(n) => Some((f, n.clone())),
                Spot::Fixed(_) => None,
            })
            .collect()
    }

    /// `vehicles`: what the gateway grants, whatever the definition asks. Named
    /// places are left out: the brain sets them once it sees them.
    pub fn to_spec(&self, uuid: &str, vehicles: bool) -> Result<NpcSpec> {
        let mut llm = self.llm.clone();
        if let Some(l) = llm.as_mut().filter(|_| !vehicles) {
            l.vehicle = false;
            l.tools.retain(|t| !ToolKind::VEHICLE.iter().any(|v| v.name() == t));
            if l.tools.is_empty() {
                l.tools.push(ToolKind::NoOp.name().into());
            }
        }
        Ok(serde_json::from_value(serde_json::json!({
            "uuid": uuid,
            "name": self.name.trim(),
            "action_profile": self.action_profile,
            "home": self.home.as_ref().and_then(Spot::fixed),
            "place_where_work": self.work_place.as_ref().and_then(Spot::fixed),
            "take_a_walk": self.take_a_walk,
            "action_timing": self.action_timing,
            "goap": self.goap,
            "llm": llm,
        }))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "format_version: 1\nname: Zoé\naction_profile: [llm_turn, take_a_walk]\nllm: {tools: [say]}\n";

    #[test]
    fn a_valid_definition_becomes_a_spec() {
        let s = Definition::parse(OK).unwrap().to_spec("u", false).unwrap();
        assert_eq!(s.name.as_deref(), Some("Zoé"));
        let llm = s.llm.unwrap();
        assert!(llm.tools == ["say"] && !llm.vehicle, "not granted");
        assert!(Definition::parse(&OK.replace("[say]", "[drive_to]")).is_err(), "NPCs do not drive in the game");
    }

    #[test]
    fn numbered_npcs_share_one_word() {
        let numbered = |more: &str| Definition::parse(&OK.replace("name: Zoé", more));
        assert!(numbered("name: Parleur\ncount: 6\nnumbered: true").unwrap().numbered);
        assert!(numbered("name: Zoé Vernier\nnumbered: true").is_err());
        assert!(numbered("name: Parleur\nnpc: Parleur A\nnumbered: true").is_err());
    }

    #[test]
    fn every_listed_action_exists() {
        let spec: NpcSpec = serde_json::from_value(serde_json::json!({ "uuid": "" })).unwrap();
        let known: Vec<&str> =
            crate::actions::ActionRegistry::catalogue(&spec, None).iter().map(|a| a.name()).collect();
        for a in ACTIONS {
            assert!(known.contains(&a), "{a}");
        }
    }

    #[test]
    fn refuses_what_a_client_may_not_do() {
        for (from, to) in [
            ("[say]", "[say, pay]"),
            ("[say]", "[wallet]"),
            ("{tools: [say]}", "{tools: [say], pay_max: 5}"),
            ("take_a_walk]", "depot_store_item]"),
            ("format_version: 1", "format_version: 2"),
            ("name: Zoé", "name: ''"),
            ("name: Zoé", "name: Zoé\nscript: rm"),
        ] {
            assert!(Definition::parse(&OK.replace(from, to)).is_err(), "{to}");
        }
        assert!(Definition::parse("format_version: 1\nname: Z\naction_profile: [llm_turn]").is_err());
        assert!(Definition::parse("format_version: 1\nname: Z\naction_profile: [go_home]").is_err());
        assert!(Definition::parse("format_version: 1\nname: Z\naction_profile: [go_home]\nschedule: {days: ['.T']}")
            .is_ok());
        assert!(Definition::parse(&format!("{OK}#{}", "x".repeat(MAX_BYTES))).is_err());
    }

    #[test]
    fn places_are_named_or_fixed_and_required_by_their_actions() {
        let d = |rest: &str| {
            Definition::parse(&format!(
                "format_version: 1\nname: Z\naction_profile: [going_to_work, go_home]\nschedule: {{days: ['.T']}}\n{rest}"
            ))
        };
        assert!(d("home: depot").is_err(), "no work_place");
        assert!(d("work_place: hammam").is_err(), "unknown place");
        assert!(d("work_place: depot\nmeal_place: canteen").is_err(), "no meals in the game");
        let ok = d("work_place: depot\nhome: {uuid: f, position: {x: 1, y: 2, z: 3}}").unwrap();
        assert_eq!(ok.named_spots(), [("work_place", "depot".to_string())]);
        let spec = ok.to_spec("u", false).unwrap();
        assert!(spec.place_where_work.is_none(), "found in game");
        assert_eq!(spec.home.unwrap().uuid, "f");
    }
}
