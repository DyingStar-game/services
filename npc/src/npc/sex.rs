//! Women and men among the NPCs: what a first name says, and what body the game draws from an NPC's id. The two are
//! drawn apart (Keycloak gives the id once the name is taken), so half of them do not go together: `client::looks`.

use std::{collections::HashMap, sync::OnceLock};

use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sex {
    Female,
    Male,
}

/// The sex a first name tells (`Réjane` or `Réjane Picot`); `None` for one of both, or unknown.
pub fn of_name(name: &str) -> Option<Sex> {
    static NAMES: OnceLock<HashMap<&'static str, Sex>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let all = |list: &'static str, sex| list.lines().filter(|l| !l.is_empty()).map(move |l| (l, sex));
        all(include_str!("first_names/female.txt"), Sex::Female)
            .chain(all(include_str!("first_names/male.txt"), Sex::Male))
            .collect()
    });
    names.get(name.split_whitespace().next()?).copied()
}

/// The body the game gives an NPC with no look of its own: `CharacterAppearance.from_uuid` there, the first draw of
/// Godot's generator (PCG32) seeded with the id's FNV-1a.
pub fn of_body(id: Uuid) -> Sex {
    let seed = id.to_string().bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    if first_draw(u64::from(seed)) & 0xff_ffff < 0x80_0000 {
        Sex::Female
    } else {
        Sex::Male
    }
}

fn first_draw(seed: u64) -> u32 {
    const INC: u64 = (1_442_695_040_888_963_407 << 1) | 1;
    let step = |s: u64| s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(INC);
    let state = step(step(0).wrapping_add(seed));
    ((((state >> 18) ^ state) >> 27) as u32).rotate_right((state >> 59) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_name_tells_the_sex_when_it_has_one() {
        assert_eq!(of_name("Réjane Picot"), Some(Sex::Female));
        assert_eq!(of_name("Salvatore Durgan"), Some(Sex::Male));
        assert_eq!(of_name("Camille Durand"), None, "one of both");
        assert_eq!(of_name("Parleur A"), None);
        assert_eq!(of_name(""), None);
    }

    /// As Godot 4.8 draws them.
    #[test]
    fn the_body_is_the_one_the_game_draws() {
        assert_eq!(first_draw(2_009_178_272), 1_407_435_193);
        let body = |id: &str| of_body(id.parse().unwrap());
        assert_eq!(body("0244b488-22c8-4d12-9c84-787836d9b22e"), Sex::Male);
        assert_eq!(body("3a3fa2ed-b2c4-47de-934b-6f89bbcacf84"), Sex::Male, "Réjane Picot, before her look");
        assert_eq!(body("4a6fc883-075e-4d6b-8ce8-3b559be9df7d"), Sex::Female, "Elvis Ledner, before his");
        assert_eq!(body("26866aa6-2889-479f-b4a9-8459f5cc6f5b"), Sex::Female);
    }
}
