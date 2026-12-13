//! A citizen of a village's background crowd lent to a talking NPC: who they are, drawn from the village's seed and
//! their number alone, so the same citizen is the same person at every meeting, whichever parleur plays them.
//!
//! The game server tells the NPC it is lent by setting its `lent` property (relayed by the gateway as `Me.lent`):
//! `{ "c": number, "v": village id, "s": the village's integer seed, "g": "f"|"m", "k": scene of their workplace }`.
//! Nothing here is stored: the persona is a pure function of those few facts.

use serde_json::Value;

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
}

/// The person a lent citizen is.
#[derive(Debug, Clone, PartialEq)]
pub struct Citizen {
    pub name: String,
    /// The persona the model plays (French, as the others).
    pub persona: String,
}

const FEMALE: [&str; 24] = [
    "Aïcha", "Maria", "Lena", "Priya", "Yuki", "Amara", "Sofia", "Nadia", "Ingrid", "Chen", "Fatou", "Elena", "Mei", "Zoé",
    "Ruth", "Camila", "Anya", "Leila", "Hana", "Ines", "Tamar", "Noor", "Greta", "Ximena",
];
const MALE: [&str; 24] = [
    "Karim", "Tomás", "Jonas", "Ravi", "Kenji", "Moussa", "Luca", "Omar", "Bjorn", "Wei", "Idris", "Mateo", "Hiro", "Yann",
    "Samuel", "Diego", "Ivan", "Tariq", "Jin", "Noé", "Ezra", "Amir", "Lars", "Emeka",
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

/// SplitMix64: the draw of one citizen, the same on every machine.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Every draw of a citizen, one per salt.
fn draw(lent: &Lent, salt: u64) -> u64 {
    mix(mix(lent.seed as u64 ^ 0xC0DE) ^ (lent.citizen as u64).wrapping_mul(0x1000_0000_01B3) ^ salt)
}

const TEMPERS: [(&str, &str); 6] = [
    ("discret", "Tu parles peu et tu pèses tes mots."),
    ("bavard", "Tu aimes bavarder et tu digresses volontiers."),
    ("méfiant", "Tu te méfies des inconnus et tu poses des questions avant de répondre."),
    ("jovial", "Tu es de bonne humeur et tu plaisantes facilement."),
    ("fatigué", "Tu es fatigué par ta journée et tu réponds sans détour."),
    ("curieux", "Tu es curieux des nouveaux venus et tu les questionnes."),
];

/// Who the lent citizen is: a name, a temper, a job, and what they know and do not.
pub fn citizen(lent: &Lent) -> Citizen {
    let given = if lent.female { FEMALE } else { MALE };
    let first = given[(draw(lent, 1) % given.len() as u64) as usize];
    let family = FAMILY[(draw(lent, 2) % FAMILY.len() as u64) as usize];
    let (temper, line) = TEMPERS[(draw(lent, 3) % TEMPERS.len() as u64) as usize];
    let name = format!("{first} {family}");
    let persona = format!(
        "Tu es {name}, {} du village. Tu es {temper}. {line} Tu {job} ; tu n'es ni un chef ni un personnage important, \
         juste quelqu'un qui vit ici. Tu ne sais rien de ce qui se passe loin du village et tu ne promets rien que tu ne \
         puisses tenir. Tu réponds en une ou deux phrases courtes.",
        if lent.female { "habitante" } else { "habitant" },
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
    fn the_persona_holds_the_name_the_job_and_the_gender() {
        let f = citizen(&Lent { female: true, workplace: Some("mine_site".into()), ..lent(3) });
        assert!(f.persona.contains(&f.name));
        assert!(f.persona.contains("habitante"));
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
