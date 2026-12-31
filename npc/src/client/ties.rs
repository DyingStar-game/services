//! The ties between the inhabitants of a village: a relative, a friend, somebody they cannot stand. The game draws them
//! among the citizens of the crowd as it draws the citizens (`CrowdTies`), each way the same, and says them with whom it
//! lends (`Lent::ties`); the narration writes those of its characters (`Definition::ties`). They are in who the person
//! is, are answered with no model, and carry the village's rumours (`mind::rumor`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    citizen::{self, Lent},
    who::{answer, english, french},
};
use crate::{
    dialogue::{normalize, Dialogue},
    error::{NpcError, Result},
};

/// As many are read of a citizen, or written for a character.
pub const MAX_TIES: usize = 6;
const MAX_SAY: usize = 300;
const MAX_NAME: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bond {
    Kin,
    Friend,
    Rival,
}

impl Bond {
    const NAMES: [(Self, &'static str); 3] = [(Self::Kin, "kin"), (Self::Friend, "friend"), (Self::Rival, "rival")];

    fn name(self) -> &'static str {
        Self::NAMES.iter().find(|(b, _)| *b == self).map_or("", |(_, n)| n)
    }
}

/// Another citizen of the village, and what they are to this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tie {
    pub citizen: i64,
    pub female: bool,
    pub bond: Bond,
}

impl Tie {
    /// `{ "c": number, "g": "f"|"m", "r": "kin"|"friend"|"rival" }`.
    pub fn from_value(v: &Value) -> Option<Self> {
        let said = v.get("r")?.as_str()?;
        Some(Self {
            citizen: v.get("c")?.as_i64()?,
            female: v.get("g").and_then(Value::as_str) == Some("f"),
            bond: Bond::NAMES.iter().find(|(_, n)| *n == said)?.0,
        })
    }

    pub fn to_value(&self) -> Value {
        json!({ "c": self.citizen, "g": if self.female { "f" } else { "m" }, "r": self.bond.name() })
    }
}

/// A tie of a character, as the narration writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Written {
    /// The other one, by their name in the game.
    pub who: String,
    pub bond: Bond,
    /// What the character says of them; a plain line without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
}

pub fn check(all: &[Written]) -> Result<()> {
    let bad = |m: &str| Err(NpcError::BadRequest(m.into()));
    if all.len() > MAX_TIES {
        return bad("a character has 6 ties at most");
    }
    for t in all {
        if t.who.trim().is_empty() || t.who.chars().count() > MAX_NAME || t.who.chars().any(char::is_control) {
            return bad("a tie names somebody: 1 to 64 characters");
        }
        if t.say.as_ref().is_some_and(|s| s.chars().count() > MAX_SAY || s.chars().any(char::is_control)) {
            return bad("what is said of somebody: 300 characters at most, on one line");
        }
    }
    Ok(())
}

/// Somebody tied, by name.
struct Known {
    name: String,
    /// Known only for a citizen; the narration's characters are named, no more.
    female: Option<bool>,
    bond: Bond,
    say: Option<String>,
}

fn first(name: &str) -> &str {
    name.split(' ').next().unwrap_or(name)
}

impl Known {
    fn of(lent: &Lent) -> Vec<Self> {
        let one = |t: &Tie| Self {
            name: citizen::name_of(lent.seed, t.citizen, t.female),
            female: Some(t.female),
            bond: t.bond,
            say: None,
        };
        lent.ties.iter().map(one).collect()
    }

    fn written(all: &[Written]) -> Vec<Self> {
        let one = |t: &Written| Self {
            name: t.who.trim().into(),
            female: None,
            bond: t.bond,
            say: t.say.clone().filter(|s| !s.trim().is_empty()),
        };
        all.iter().map(one).collect()
    }

    /// « ta sœur Mei »: how they are spoken of to whoever they are tied to.
    fn yours(&self) -> String {
        let name = first(&self.name);
        match (self.bond, self.female) {
            (Bond::Kin, Some(true)) => format!("ta sœur {name}"),
            (Bond::Kin, Some(false)) => format!("ton frère {name}"),
            (Bond::Kin, None) => format!("{name}, de ta famille"),
            (Bond::Friend, Some(true)) => format!("ton amie {name}"),
            (Bond::Friend, _) => format!("ton ami {name}"),
            (Bond::Rival, _) => name.to_string(),
        }
    }

    fn persona(&self) -> String {
        let who = &self.name;
        let is = match (self.bond, self.female) {
            (Bond::Kin, Some(true)) => format!("{who} est ta sœur et vit ici aussi"),
            (Bond::Kin, Some(false)) => format!("{who} est ton frère et vit ici aussi"),
            (Bond::Kin, None) => format!("{who} est de ta famille"),
            (Bond::Friend, Some(_)) => format!("{who} est de ta brigade et tu peux compter dessus"),
            (Bond::Friend, None) => format!("tu peux compter sur {who}"),
            (Bond::Rival, Some(_)) => format!("tu ne supportes pas {who}, de ta brigade"),
            (Bond::Rival, None) => format!("tu ne supportes pas {who}"),
        };
        match &self.say {
            Some(say) => format!("{is} (« {say} »)"),
            None => is,
        }
    }

    /// What is said of them, in French and in English.
    fn said(&self) -> (String, String) {
        if let Some(say) = &self.say {
            return (say.clone(), say.clone());
        }
        let name = first(&self.name);
        let (fr, en) = match (self.bond, self.female) {
            (Bond::Kin, Some(true)) => (
                format!("{name}, c'est ma sœur. Elle vit ici aussi, on se serre les coudes."),
                format!("{name}'s my sister. She lives here too, we stick together."),
            ),
            (Bond::Kin, Some(false)) => (
                format!("{name}, c'est mon frère. Il vit ici aussi, on se serre les coudes."),
                format!("{name}'s my brother. He lives here too, we stick together."),
            ),
            (Bond::Kin, None) => (format!("{name}, c'est la famille."), format!("{name} is family.")),
            (Bond::Friend, Some(_)) => (
                format!("{name} est de ma brigade. On se couvre, tous les deux."),
                format!("{name} is on my crew. We cover for each other."),
            ),
            (Bond::Friend, None) => (
                format!("{name} ? Quelqu'un de bien. On s'entraide."),
                format!("{name}? Good people. We help each other."),
            ),
            (Bond::Rival, _) => {
                (format!("{name} ? Ne me parle pas de {name}."), format!("{name}? Don't talk to me about {name}."))
            }
        };
        (fr, en)
    }
}

fn told(all: &[Known]) -> String {
    if all.is_empty() {
        return String::new();
    }
    format!(" Ceux qui comptent pour toi : {}.", all.iter().map(Known::persona).collect::<Vec<_>>().join(" ; "))
}

/// Whole questions about each kind of tie.
fn asked(bond: Bond) -> (&'static [&'static str], &'static [&'static str]) {
    match bond {
        Bond::Kin => (
            &["ta famille", "votre famille", "de la famille", "ton frère", "ta sœur", "des frères et sœurs"],
            &["your family", "any family", "your brother", "your sister"],
        ),
        Bond::Friend => (
            &["tes amis", "des amis", "un ami", "vos amis", "tes collègues", "ta brigade", "tes potes"],
            &["your friends", "any friends", "your crew", "your coworkers"],
        ),
        Bond::Rival => (
            &["des ennemis", "un ennemi", "que tu n'aimes pas", "que tu ne supportes pas", "que tu détestes"],
            &["any enemies", "you don't like", "you can't stand", "you hate"],
        ),
    }
}

fn answers(all: &[Known]) -> Vec<Dialogue> {
    let owned = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let mut out = Vec::new();
    for (i, k) in all.iter().enumerate() {
        let (fr, en) = k.said();
        let names = [normalize(&k.name), normalize(first(&k.name))];
        let words = |join: fn(&str) -> Vec<String>| names.iter().flat_map(|n| join(n)).collect::<Vec<_>>();
        out.extend(answer(format!("who_tie_{i}"), (words(french), fr), (words(english), en)));
    }
    for (bond, name) in Bond::NAMES {
        let of: Vec<(String, String)> = all.iter().filter(|k| k.bond == bond).map(Known::said).collect();
        if of.is_empty() {
            continue;
        }
        let (fr, en): (Vec<_>, Vec<_>) = of.into_iter().unzip();
        let words = asked(bond);
        out.extend(answer(format!("who_ties_{name}"), (owned(words.0), fr.join(" ")), (owned(words.1), en.join(" "))));
    }
    out
}

/// The ties of a citizen, for the model.
pub fn told_of(lent: &Lent) -> String {
    told(&Known::of(lent))
}

/// The questions about them a citizen answers with no model.
pub fn answers_of(lent: &Lent) -> Vec<Dialogue> {
    answers(&Known::of(lent))
}

/// Whom a citizen hears the rumours from first: who they are kept as, and how they are called.
pub fn close_to(lent: &Lent) -> Vec<(Uuid, String)> {
    let of = lent.ties.iter().zip(Known::of(lent)).filter(|(t, _)| t.bond != Bond::Rival);
    of.map(|(t, k)| (citizen::id_of(&lent.village, t.citizen), k.yours())).collect()
}

/// The same three for a character of the narration. `id_of`: the NPC in the game under a name.
pub fn told_written(all: &[Written]) -> String {
    told(&Known::written(all))
}

pub fn answers_written(all: &[Written]) -> Vec<Dialogue> {
    answers(&Known::written(all))
}

pub fn close_written(all: &[Written], id_of: impl Fn(&str) -> Option<Uuid>) -> Vec<(Uuid, String)> {
    let of = Known::written(all).into_iter().filter(|k| k.bond != Bond::Rival);
    of.filter_map(|k| Some((id_of(&k.name)?, k.yours()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::{Dialogues, Line, Outcome};

    fn lent() -> Lent {
        let l = Lent::from_value(&json!({ "c": 1, "v": "v", "s": 4242, "b": [
            { "c": 100_007, "g": "f", "r": "kin" }, { "c": 8, "g": "m", "r": "friend" },
            { "c": 9, "g": "m", "r": "rival" }, { "c": 9, "g": "m", "r": "spouse" },
        ] }))
        .unwrap();
        assert_eq!(l.ties.len(), 3, "a bond it does not know is left out");
        assert_eq!(Lent::from_value(&l.to_value()), Some(l.clone()), "kept");
        l
    }

    fn said(list: Vec<Dialogue>, text: &str, lang: Option<&str>) -> Option<String> {
        match Dialogues::new(list).heard_in("p", text, lang, std::time::Instant::now(), &Default::default()) {
            Outcome::Reply { line: Line::Exact(s), ended: true, .. } => Some(s),
            _ => None,
        }
    }

    #[test]
    fn a_citizen_knows_their_own_and_says_so_without_a_model() {
        let l = lent();
        let name = |c, f| citizen::name_of(4242, c, f);
        let (sister, friend, rival) = (name(100_007, true), name(8, false), name(9, false));
        let ask = |text: &str, lang| said(answers_of(&l), text, lang);
        assert!(ask("Tu as de la famille ici ?", None).unwrap().contains("ma sœur"));
        assert!(ask(&format!("Tu connais {} ?", first(&sister)), None).unwrap().contains("ma sœur"));
        assert!(ask(&format!("Do you know {friend}?"), Some("en")).unwrap().contains("crew"));
        assert!(ask("Il y a quelqu'un que tu ne supportes pas ?", None).unwrap().contains(first(&rival)));
        assert_eq!(ask("Il fait beau", None), None);
        let persona = citizen::citizen(&l).persona;
        assert!(persona.contains(&format!("{sister} est ta sœur")) && persona.contains(&rival));
        let close = close_to(&l);
        assert_eq!(close.len(), 2, "a rival tells them nothing");
        assert_eq!(close[0], (citizen::id_of("v", 100_007), format!("ta sœur {}", first(&sister))));
    }

    #[test]
    fn the_narration_writes_those_of_its_characters() {
        let all = [
            Written { who: "Léa Novak".into(), bond: Bond::Kin, say: Some("Ma cousine. On ne se parle plus.".into()) },
            Written { who: "Karl".into(), bond: Bond::Friend, say: None },
        ];
        check(&all).unwrap();
        assert!(check(&[Written { who: " ".into(), bond: Bond::Kin, say: None }]).is_err());
        assert_eq!(said(answers_written(&all), "Où est Léa ?", None).unwrap(), "Ma cousine. On ne se parle plus.");
        assert!(told_written(&all).contains("tu peux compter sur Karl"));
        let karl = Uuid::from_u128(7);
        let close = close_written(&all, |n| (n == "Karl").then_some(karl));
        assert_eq!(close, [(karl, "ton ami Karl".to_string())]);
        assert_eq!(told_written(&[]), "");
    }
}
