//! What an NPC looks like: its definition's `appearance`, else one its role wants (a mayor is no youth in a T-shirt),
//! else one that goes with its first name when the body the game would draw from its id does not. Sent once a session
//! (`Act::SetAppearance`): the game checks it, keeps it and shows it to everyone.

use std::{collections::HashMap, sync::OnceLock};

use uuid::Uuid;

use crate::{
    hash::stable_hash,
    npc::sex::{self, Sex},
};

/// The looks of whoever has no role of their own in `looks.yaml`.
const ANYONE: &str = "villager";

/// role -> sex -> looks, written by the game's `tools/npc/npc_looks.tscn`.
fn prepared() -> &'static HashMap<String, HashMap<String, Vec<String>>> {
    static LOOKS: OnceLock<HashMap<String, HashMap<String, Vec<String>>>> = OnceLock::new();
    LOOKS.get_or_init(|| serde_yaml::from_str(include_str!("looks.yaml")).expect("looks.yaml"))
}

/// The look to give the NPC `id` named `name`; `own`: its definition's; `role`: `mayor`, `merchant`… `None` = the one
/// the game draws from its id suits it.
pub fn look_of(id: Uuid, name: &str, role: Option<&str>, own: Option<&str>) -> Option<String> {
    if let Some(look) = own {
        return Some(look.to_string());
    }
    let named = sex::of_name(name);
    let role = role.filter(|r| *r != ANYONE && prepared().contains_key(*r));
    let sex = match (role, named) {
        (Some(_), named) => named.unwrap_or_else(|| sex::of_body(id)),
        (None, Some(named)) if named != sex::of_body(id) => named,
        _ => return None,
    };
    let looks = prepared().get(role.unwrap_or(ANYONE))?.get(match sex {
        Sex::Female => "female",
        Sex::Male => "male",
    })?;
    // The high bits: FNV-1a's low ones barely move between close inputs.
    let n = (stable_hash(&["look", &id.to_string()]) >> 32) as usize;
    looks.get(n % looks.len().max(1)).cloned()
}

/// What the model is told of its sex, by its first name.
pub fn told(name: &str) -> Option<&'static str> {
    sex::of_name(name).map(|s| match s {
        Sex::Female => "Tu es une femme : tu parles de toi au féminin.",
        Sex::Male => "Tu es un homme : tu parles de toi au masculin.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::act::MAX_APPEARANCE;

    const REJANE: &str = "3a3fa2ed-b2c4-47de-934b-6f89bbcacf84"; // a man's body
    const BRICE: &str = "0244b488-22c8-4d12-9c84-787836d9b22e"; // a man's body

    fn look(id: &str, name: &str, role: Option<&str>) -> Option<String> {
        look_of(id.parse().unwrap(), name, role, None)
    }

    fn is_one_of(look: &Option<String>, role: &str, sex: &str) -> bool {
        look.as_ref().is_some_and(|l| prepared()[role][sex].contains(l))
    }

    #[test]
    fn a_villager_whose_body_suits_the_name_keeps_it() {
        assert_eq!(look(BRICE, "Brice Rodriguez", None), None);
        assert_eq!(look(BRICE, "Parleur A", None), None, "a parleur wears its citizen's");
        assert!(is_one_of(&look(REJANE, "Réjane Picot", None), "villager", "female"));
        assert!(is_one_of(&look(REJANE, "Réjane Picot", Some("storekeeper")), "villager", "female"));
    }

    #[test]
    fn a_mayor_looks_the_part_always_the_same() {
        let l = look(BRICE, "Brice Rodriguez", Some("mayor"));
        assert!(is_one_of(&l, "mayor", "male"));
        assert_eq!(l, look(BRICE, "Brice Rodriguez", Some("mayor")));
        assert!(is_one_of(&look(REJANE, "Réjane Picot", Some("mayor")), "mayor", "female"));
        assert!(is_one_of(&look(BRICE, "Camille Durand", Some("mayor")), "mayor", "male"), "the body's sex");
    }

    #[test]
    fn a_definition_s_look_comes_first() {
        let id = REJANE.parse().unwrap();
        assert_eq!(look_of(id, "Réjane Picot", Some("mayor"), Some("Bx5x")).as_deref(), Some("Bx5x"));
    }

    #[test]
    fn the_prepared_looks_pass_the_gateway_and_are_all_different() {
        let all: Vec<&String> = prepared().values().flat_map(|s| s.values()).flatten().collect();
        assert!(all.len() > 100);
        assert_eq!(all.len(), all.iter().collect::<std::collections::HashSet<_>>().len());
        assert!(
            all.iter()
                .all(|l| l.len() <= MAX_APPEARANCE
                    && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        );
    }
}
