//! A citizen of a village's background crowd lent to a talking NPC: who they are, drawn from the village's seed and
//! their number alone, so the same citizen is the same person at every meeting, whichever parleur plays them.
//!
//! The game server tells the NPC it is lent by setting its `lent` property (relayed by the gateway as `Me.lent`):
//! `{ "c": number, "v": village id, "s": the village's integer seed, "g": "f"|"m", "k": scene of their workplace }`.
//! Nothing here is stored: the persona is a pure function of those few facts.

use serde_json::{json, Value};
use uuid::Uuid;

use crate::hash::stable_hash;

/// What a lent NPC still does: talk (greet whoever comes near, answer them). Nothing that would walk it away from the spot.
pub const LENT_ACTIONS: [&str; 2] = ["llm_turn", "detect_player_and_greet"];

/// Whether the NPC named `name` only lends its body to citizens: the game knows them by this prefix
/// (`CrowdBorrowServer.PARLEUR_PREFIX`).
pub fn is_parleur(name: &str) -> bool {
    name.starts_with("Parleur")
}

/// What the game says of the citizen whose place the NPC's body has taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Lent {
    pub citizen: i64,
    pub village: String,
    pub seed: i64,
    pub female: bool,
    /// Scene file name (without extension) of their workplace, if any.
    pub workplace: Option<String>,
}

impl Lent {
    /// Reads the `lent` property; `None` when it is absent, cleared or malformed.
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        Some(Self {
            citizen: o.get("c")?.as_i64()?,
            village: o.get("v")?.as_str()?.to_string(),
            seed: o.get("s")?.as_i64()?,
            female: o.get("g").and_then(Value::as_str) == Some("f"),
            workplace: o.get("k").and_then(Value::as_str).filter(|k| !k.is_empty()).map(str::to_string),
        })
    }

    /// As [`from_value`](Self::from_value) reads it.
    pub fn to_value(&self) -> Value {
        let sex = if self.female { "f" } else { "m" };
        json!({ "c": self.citizen, "v": self.village, "s": self.seed, "g": sex, "k": self.workplace })
    }
}

/// The person a lent citizen is.
#[derive(Debug, Clone, PartialEq)]
pub struct Citizen {
    pub name: String,
    /// The persona the model plays (French, as the others).
    pub persona: String,
}

const FEMALE: [&str; 24] = [
    "Aïcha", "Maria", "Lena", "Priya", "Yuki", "Amara", "Sofia", "Nadia", "Ingrid", "Chen", "Fatou", "Elena", "Mei",
    "Zoé", "Ruth", "Camila", "Anya", "Leila", "Hana", "Ines", "Tamar", "Noor", "Greta", "Ximena",
];
const MALE: [&str; 24] = [
    "Karim", "Tomás", "Jonas", "Ravi", "Kenji", "Moussa", "Luca", "Omar", "Bjorn", "Wei", "Idris", "Mateo", "Hiro",
    "Yann", "Samuel", "Diego", "Ivan", "Tariq", "Jin", "Noé", "Ezra", "Amir", "Lars", "Emeka",
];
const FAMILY: [&str; 24] = [
    "Okafor", "Silva", "Novak", "Sharma", "Tanaka", "Diallo", "Rossi", "Haddad", "Larsen", "Zhou", "Traoré", "Moreno",
    "Sato", "Dupont", "Cohen", "Reyes", "Volkov", "Nasser", "Park", "Lemaire", "Mizrahi", "Ahmadi", "Berg", "Mbeki",
];

/// How a workplace is told in a persona. Only what the game really has.
fn job_of(workplace: Option<&str>) -> &'static str {
    match workplace {
        Some("cargo_depot") => "travaille au dépôt de marchandises du village",
        Some("garage") => "travaille au garage du village",
        Some("mine_portal" | "mine_site" | "mine_administration" | "mine_maintenance") => "travaille à la mine",
        Some("changing_rooms") => "travaille aux vestiaires de la mine",
        _ => "a un travail ordinaire au village",
    }
}

/// One draw of a citizen among `n`, the same on every machine and every build ([`stable_hash`]), one per salt. The high
/// bits: FNV-1a's low bits barely move between close inputs (citizens 17 and 18).
fn pick(lent: &Lent, salt: &str, n: usize) -> usize {
    ((stable_hash(&["citizen", &lent.seed.to_string(), &lent.citizen.to_string(), salt]) >> 32) % n as u64) as usize
}

/// The citizen's own id, whichever body stands for them: their notes and their talks are kept under it.
pub fn citizen_id(lent: &Lent) -> Uuid {
    let part = |salt| stable_hash(&["citizen-id", &lent.village, &lent.citizen.to_string(), salt]);
    Uuid::from_u64_pair(part("high"), part("low"))
}

const TEMPERS: [(&str, &str); 6] = [
    ("discret", "Tu parles peu et tu pèses tes mots."),
    ("bavard", "Tu aimes bavarder et tu digresses volontiers."),
    ("méfiant", "Tu te méfies des inconnus et tu poses des questions avant de répondre."),
    ("jovial", "Tu es de bonne humeur et tu plaisantes facilement."),
    ("fatigué", "Tu es fatigué par ta journée et tu réponds sans détour."),
    ("curieux", "Tu es curieux des nouveaux venus et tu les questionnes."),
];

/// Their name. The game draws the same one (`citizen_name.gd`): the lists, their order and the draw go together.
pub fn citizen_name(lent: &Lent) -> String {
    let given = if lent.female { FEMALE } else { MALE };
    format!("{} {}", given[pick(lent, "first", given.len())], FAMILY[pick(lent, "family", FAMILY.len())])
}

/// Who the lent citizen is: a name, a temper, a job, and what they know and do not.
pub fn citizen(lent: &Lent) -> Citizen {
    let name = citizen_name(lent);
    let (temper, line) = TEMPERS[pick(lent, "temper", TEMPERS.len())];
    let persona = format!(
        "Tu es {name}, {} du village. Tu es {temper}. {line} {gender} Tu {job} ; tu n'es ni un chef ni un personnage important, \
         juste quelqu'un qui vit ici. Tu ne sais rien de ce qui se passe loin du village et tu ne promets rien que tu ne \
         puisses tenir. Tu réponds en une ou deux phrases courtes.",
        if lent.female { "habitante" } else { "habitant" },
        gender = if lent.female {
            "Tu es une femme : tu parles de toi au féminin."
        } else {
            "Tu es un homme : tu parles de toi au masculin."
        },
        job = job_of(lent.workplace.as_deref()),
    );
    Citizen { name, persona }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lent(c: i64) -> Lent {
        Lent { citizen: c, village: "v".into(), seed: 4242, female: false, workplace: Some("garage".into()) }
    }

    #[test]
    fn the_same_citizen_is_the_same_person() {
        assert_eq!(citizen(&lent(17)), citizen(&lent(17)));
    }

    #[test]
    fn the_names_are_those_the_game_draws() {
        // The game draws them too, to show the name once given (DyingStar, citizen_name.gd and test_acquaintances.gd).
        let name = |seed, citizen, female| citizen_name(&Lent { citizen, seed, female, ..lent(0) });
        assert_eq!(name(4242, 17, false), "Luca Moreno");
        assert_eq!(name(4242, 17, true), "Sofia Moreno");
        assert_eq!(name(-7, 1976, true), "Anya Haddad");
        assert_eq!(name(918273645, 14799, false), "Idris Volkov");
    }

    #[test]
    fn a_citizen_has_an_id_of_their_own_and_reads_back_as_written() {
        assert_eq!(citizen_id(&lent(17)), citizen_id(&Lent { workplace: None, ..lent(17) }));
        assert_ne!(citizen_id(&lent(17)), citizen_id(&lent(18)));
        assert_ne!(citizen_id(&lent(17)), citizen_id(&Lent { village: "w".into(), ..lent(17) }));
        assert_eq!(Lent::from_value(&lent(17).to_value()), Some(lent(17)));
        let idle = Lent { workplace: None, female: true, ..lent(3) };
        assert_eq!(Lent::from_value(&idle.to_value()), Some(idle));
    }

    #[test]
    fn citizens_are_told_apart() {
        let names: std::collections::HashSet<String> = (0..200).map(|c| citizen(&lent(c)).name).collect();
        assert!(names.len() > 100, "{} names for 200 citizens", names.len());
    }

    #[test]
    fn another_village_gives_another_person() {
        let other = Lent { seed: 7, ..lent(17) };
        assert_ne!(citizen(&lent(17)), citizen(&other));
    }

    #[test]
    fn a_parleur_is_known_by_its_name() {
        assert!(is_parleur("Parleur A"));
        assert!(!is_parleur("Karl Weber"));
    }

    #[test]
    fn the_persona_holds_the_name_the_job_and_the_gender() {
        let f = citizen(&Lent { female: true, workplace: Some("mine_site".into()), ..lent(3) });
        assert!(f.persona.contains(&f.name));
        assert!(f.persona.contains("habitante") && f.persona.contains("au féminin"));
        assert!(f.persona.contains("la mine"));
        assert!(citizen(&lent(3)).persona.contains("garage"));
        assert!(citizen(&Lent { workplace: None, ..lent(3) }).persona.contains("ordinaire"));
    }

    #[test]
    fn the_property_is_read_or_refused() {
        let ok = Lent::from_value(&json!({ "c": 5, "v": "abc", "s": 99, "g": "f", "k": "cargo_depot" })).unwrap();
        assert_eq!((ok.citizen, ok.village.as_str(), ok.seed, ok.female), (5, "abc", 99, true));
        assert_eq!(ok.workplace.as_deref(), Some("cargo_depot"));
        assert!(Lent::from_value(&json!({ "c": 5 })).is_none());
        assert!(Lent::from_value(&json!(null)).is_none());
        assert!(Lent::from_value(&json!("")).is_none());
        assert_eq!(Lent::from_value(&json!({ "c": 1, "v": "a", "s": 2, "k": "" })).unwrap().workplace, None);
    }
}
