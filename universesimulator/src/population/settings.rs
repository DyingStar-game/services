//! Settings: default -> village type -> one village (the same layering as the world file's profiles).
//! Every setting has a provisional **neutral** value; the real ones come with the lore and the designers.
//! A factor whose resource does not exist yet (food) is 1, so nobody starves before it exists.

use std::collections::HashMap;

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
    // The most background citizens a client draws in a village (a display budget, set here so that a test tier needs
    // no option on any machine): 0 = the client's own default
    ("crowd_draw_cap", 300.0),
    // Statuses in ARES's order (narrative documentation), as shares of those who work at the village's production; the
    // rest are itinerant workers. The game draws each citizen's status from them.
    ("status_refugee_share", 0.05),
    ("status_worker_share", 0.03),
    ("status_foreman_share", 0.03),
    // Transfers: an itinerant worker stays this many real days at most, then another takes their place (0 = never). Those
    // who count for players stay (`village_kept`).
    ("crowd_transfer_days", 30.0),
    // Curfew of the itinerant workers, but on production sites: hour of the village's day (0..24) they are in by; 0 = none
    ("crowd_curfew_hour", 22.0),
    // To look at another hour of a village's day (tests, filming): hours its people are moved on by, the sky and the NPCs
    // staying where they are (-24..24); 0 = they live by their sun
    ("crowd_hour_shift", 0.0),
    // An officer's visit: one in each period of that many real days (0 = never), and how long it lasts
    ("event_inspection_every_days", 7.0),
    ("event_inspection_hours", 12.0),
    // A convoy of refugees: the same; the share of the production's posts whose people it takes away and replaces (on top of
    // `status_refugee_share`); and how long (days) the village talks of it
    ("event_convoy_every_days", 14.0),
    ("event_convoy_share", 0.04),
    ("event_convoy_fade_days", 4.0),
    // Couplage: the population acts on the economy (0 = no)
    ("couple_economy", 0.0),
    // What the crowd earns and spends (`population::economy`, reflexions 2026-12-27), in observation: 0 = no, 1 = yes.
    // Every amount is 0 until the designers give it.
    ("crowd_economy", 0.0),
    // Who holds the posts of the services, as shares of those who work: the sums of the game's `CrowdStatus.POSTS`
    // (guards; workers of the canteen, the shop...; executives of the town hall, the mine's administration...)
    ("service_guard_share", 0.02),
    ("service_worker_share", 0.04),
    ("service_executive_share", 0.017),
    // Nobody retires at ARES's
    ("crowd_elder_work_share", 1.0),
    ("work_hours_per_day", 10.0),
    // The share of its work a village always has, supplied by the power itself: 0 = only what players deliver
    ("crowd_activity_floor", 0.0),
    // Pay: by the task (a full day's quota) or by the hour; a refugee's share paid in coupons
    ("pay_itinerant_day", 0.0),
    ("pay_refugee_day", 0.0),
    ("pay_refugee_coupon_share", 0.0),
    ("pay_worker_hour", 0.0),
    ("pay_foreman_hour", 0.0),
    ("pay_executive_day", 0.0),
    // The share of an executive's pay that leaves the planet (imported goods)
    ("executive_import_share", 0.0),
    // Lodging: a bunk by the night, a lease and a loan by the month of 30 days
    ("lodging_itinerant_night", 0.0),
    ("lodging_refugee_month", 0.0),
    ("lodging_resident_month", 0.0),
    // The share of what is left that goes to the power's shops in a day
    ("crowd_spend_share_day", 0.0),
    // The most a village's fund grows to, in days of its full wages
    ("crowd_fund_days", 30.0),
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

    /// These settings with [changes] over them.
    pub fn with(&self, changes: &HashMap<String, f64>) -> Self {
        let mut out = self.clone();
        out.values.extend(changes.iter().map(|(k, v)| (k.clone(), *v)));
        out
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

}
