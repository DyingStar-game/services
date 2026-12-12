//! Settings: default -> village type -> one village (the same layering as the world file's profiles).
//! Every setting has a provisional **neutral** value; the real ones come with the lore and the designers.
//! A factor whose resource does not exist yet (food) is 1, so nobody starves before it exists.

use std::collections::HashMap;

/// The posts a village may have (a trade is a post): `post_<name>` says whether it has one, `post_<name>_filling`
/// how it is filled. A trade only real gameplay has (the storekeeper of a depot) goes here, with its two keys below.
pub const POSTS: &[&str] = &["mayor", "merchant", "storekeeper"];

/// The post's kind, without its slot number: `storekeeper_3` -> `storekeeper`. A trade with several holders
/// (`post_storekeeper` = 5) has one post per slot: `storekeeper`, `storekeeper_2`, ... `storekeeper_5`.
pub fn post_base(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => name,
    }
}

/// Name of the `slot`-th post (from 1) of a kind.
pub fn slot_name(base: &str, slot: usize) -> String {
    if slot <= 1 { base.to_string() } else { format!("{base}_{slot}") }
}

/// Most slots a kind of post may have.
pub const MAX_SLOTS: usize = 50;

/// Known keys with their provisional values. The database only stores what was changed.
const DEFAULTS: &[(&str, f64)] = &[
    // Time
    ("hours_per_year", 24.0),   // one demographic year per real day
    ("step_hours", 1.0),        // real hours between two steps
    ("max_catchup_steps", 24.0),
    // Life stages (years)
    ("child_years", 15.0),
    ("adult_years", 45.0),
    // Births (per adult per year, before factors)
    ("birth_rate", 0.03), // about the replacement rate with the stage lengths above
    ("birth_food_weight", 0.0),
    ("birth_prosperity_weight", 0.0),
    // Deaths (per person per year)
    ("death_rate_child", 0.002),
    ("death_rate_adult", 0.006),
    ("death_rate_elder", 0.08),
    ("famine_death_rate", 0.0),
    // Migrations
    ("migration_rate", 0.0),
    ("migration_prosperity_weight", 0.0),
    ("migration_max_distance_m", 0.0), // 0 = no limit
    ("external_arrivals_per_year", 0.0),
    ("external_departure_rate", 0.0),
    // Prosperity indicators weights
    ("prosperity_stock_weight", 1.0),
    // Notables
    ("notable_start_share", 0.01),
    ("notable_inherit_probability", 1.0),
    ("notable_mutation", 0.0),
    // Posts: how many the village has (0 none, 1 one, 5 five storekeepers); vacancy delay in years; weights of the draw
    ("post_mayor", 1.0),
    ("post_merchant", 1.0),
    ("post_vacancy_years", 0.1),
    // How a vacant post is filled: 0 = the village draws (weighted), 1 = the sovereign power appoints
    // (ARES: the best score, no chance), 2 = election (not written yet: drawn as 0 until it is)
    ("post_mayor_filling", 1.0),
    ("post_merchant_filling", 0.0),
    // A trade: none unless a village (or a type of village) asks for one; the villagers "choose" it by default
    ("post_storekeeper", 0.0),
    ("post_storekeeper_filling", 0.0),
    ("post_weight_character", 1.0),
    ("post_weight_seniority", 1.0),
    ("post_weight_wealth", 1.0),
    // Fund (the village's money), provisional start per inhabitant
    ("fund_start_per_capita", 0.0),
    // Succession
    ("succession_heirs_share", 1.0),
    ("succession_commune_share", 0.0),
    // Couplage: the population acts on the economy (0 = no)
    ("couple_economy", 0.0),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    values: HashMap<String, f64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { values: DEFAULTS.iter().map(|(k, v)| (k.to_string(), *v)).collect() }
    }
}

impl Settings {
    /// Applies layers in order (later wins); unknown keys are ignored so an old row never breaks a step.
    pub fn layered(layers: &[&HashMap<String, f64>]) -> Self {
        let mut s = Self::default();
        for layer in layers {
            for (k, v) in layer.iter() {
                if v.is_finite() && DEFAULTS.iter().any(|(d, _)| d == k) {
                    s.values.insert(k.clone(), *v);
                }
            }
        }
        s
    }

    pub fn get(&self, key: &str) -> f64 {
        self.values.get(key).copied().unwrap_or_else(|| panic!("unknown population setting {key}"))
    }

    pub fn known_keys() -> impl Iterator<Item = &'static str> {
        DEFAULTS.iter().map(|(k, _)| *k)
    }

    pub fn is_known(key: &str) -> bool {
        DEFAULTS.iter().any(|(k, _)| *k == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_override_in_order_and_unknown_keys_are_dropped() {
        let ty = HashMap::from([("birth_rate".to_string(), 0.1), ("nonsense".to_string(), 9.0)]);
        let village = HashMap::from([("birth_rate".to_string(), 0.2)]);
        let s = Settings::layered(&[&ty, &village]);
        assert_eq!(s.get("birth_rate"), 0.2);
        assert_eq!(Settings::layered(&[&ty]).get("birth_rate"), 0.1);
        assert!(!Settings::is_known("nonsense"));
        assert_eq!(s.get("child_years"), 15.0);
    }

    #[test]
    fn defaults_are_neutral_for_unavailable_resources() {
        let s = Settings::default();
        assert_eq!(s.get("birth_food_weight"), 0.0);
        assert_eq!(s.get("famine_death_rate"), 0.0);
        assert_eq!(s.get("couple_economy"), 0.0);
        assert_eq!(s.get("notable_inherit_probability"), 1.0);
    }

    #[test]
    fn every_post_has_its_count_and_its_filling_setting() {
        for p in POSTS {
            assert!(Settings::is_known(&format!("post_{p}")) && Settings::is_known(&format!("post_{p}_filling")), "{p}");
        }
    }

    #[test]
    fn slots_are_named_and_read_back() {
        assert_eq!(slot_name("storekeeper", 1), "storekeeper");
        assert_eq!(slot_name("storekeeper", 3), "storekeeper_3");
        assert_eq!(post_base("storekeeper_3"), "storekeeper");
        assert_eq!(post_base("storekeeper"), "storekeeper");
        assert_eq!(post_base("a_b"), "a_b");
    }
}
