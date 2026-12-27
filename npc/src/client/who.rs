//! Who is who in a village: its head, and the citizens who hold an office or head a company there. Whoever lives in it
//! knows them by name, tells the model so, and answers « qui est le Second ? » with a written line, with no model.
//!
//! The game server says who holds what with each citizen it lends (`Lent::notables`: it alone gives the offices to
//! citizens); universesimulator says who heads the village (`client::embodiment`).

use std::collections::HashMap;

use serde_json::json;

use super::citizen::{self, Lent, Notable};
use crate::dialogue::{normalize, Dialogue};

/// Who is who, by village.
pub type Directory = HashMap<String, Village>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Village {
    /// The title of its head, and their name.
    pub head: Option<(String, String)>,
    pub seed: i64,
    pub notables: Vec<Notable>,
}

/// Who is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Me {
    Head,
    Citizen(i64),
}

/// What the head of a village is called when their power has no word for it.
const USUAL_HEAD: &str = "Maire";

/// Other words for the head of a village, in French and in English, and whole questions about them.
const HEAD_FR: [&str; 5] = ["directeur", "directrice", "chef", "patron", "maire"];
const HEAD_EN: [&str; 6] = ["director", "site director", "head", "chief", "boss", "mayor"];
const RULES_FR: [&str; 4] = ["qui commande ici", "qui dirige ici", "qui dirige le village", "qui est responsable ici"];
const RULES_EN: [&str; 3] = ["who is in charge", "who s in charge", "who runs this place"];

/// How an office is asked about: each before its title, whatever the article.
const ASKED_FR: [&str; 10] = [
    "qui est",
    "c est qui",
    "ou est",
    "ou se trouve",
    "ou trouver",
    "cherche",
    "parler a",
    "connais",
    "connaissez",
    "nom de",
];
const ASKED_EN: [&str; 9] =
    ["who is", "who s", "where is", "where s", "find", "looking for", "speak to", "talk to", "know"];

/// Where somebody works, as it is said to a passer-by. Only what the game really has.
fn place(workplace: Option<&str>) -> (&'static str, &'static str) {
    match workplace {
        Some("town_hall") => (", à la mairie", ", at the town hall"),
        Some("geology_department") => (", au bureau de géologie", ", at the geology office"),
        Some("mine_administration") => (", à l'administration de la mine", ", at the mine's offices"),
        _ => ("", ""),
    }
}

/// `asked` before `what`, with each way French joins them (« parler au », « nom du », « où est l' »).
pub(super) fn french(what: &str) -> Vec<String> {
    let mut out = Vec::new();
    for asked in ASKED_FR {
        for article in ["", "le ", "la ", "l "] {
            out.push(format!("{asked} {article}{what}"));
        }
    }
    out.extend([format!("parler au {what}"), format!("nom du {what}")]);
    out
}

pub(super) fn english(what: &str) -> Vec<String> {
    ASKED_EN.iter().flat_map(|a| [format!("{a} {what}"), format!("{a} the {what}")]).collect()
}

/// One line said to one question, in French and in English.
pub(super) fn answer(id: String, fr: (Vec<String>, String), en: (Vec<String>, String)) -> Option<Dialogue> {
    let of = |(words, say): (Vec<String>, String)| {
        let file = json!({
            "format_version": 1,
            "id": &id,
            "start": { "match": words, "node": "who" },
            "nodes": { "who": { "say": say, "end": true } },
        });
        serde_json::from_value(file).ok().and_then(|f| Dialogue::from_file(f).ok()).map(Dialogue::passing)
    };
    Some(of(fr)?.in_language("en", of(en)?))
}

impl Village {
    /// What `lent` says of its village, kept over what was known.
    pub fn learn(directory: &mut Directory, lent: &Lent) {
        if !lent.notables.is_empty() {
            let village = directory.entry(lent.village.clone()).or_default();
            village.seed = lent.seed;
            village.notables.clone_from(&lent.notables);
        }
    }

    fn name_of(&self, n: &Notable) -> String {
        citizen::name_of(self.seed, n.citizen, n.female)
    }

    /// Who holds what: each title and name, but titles several have.
    pub fn holders(&self) -> Vec<(String, String)> {
        let head = self.head.iter().map(|(t, n)| (titled(t).to_string(), n.clone()));
        let all: Vec<_> = head.chain(self.notables.iter().map(|n| (office(n).0, self.name_of(n)))).collect();
        let once = |t: &str| all.iter().filter(|(x, _)| x == t).count() == 1;
        all.iter().filter(|(t, _)| once(t)).cloned().collect()
    }

    /// Those they know, for the model; empty when there is nobody but them.
    pub fn told(&self, me: Me) -> String {
        let head = self.head.as_ref().filter(|_| me != Me::Head).map(|(t, n)| format!("{n} ({})", titled(t)));
        let others = self.notables.iter().filter(|n| me != Me::Citizen(n.citizen)).map(|n| {
            let (title, _) = office(n);
            format!("{} ({title}{})", self.name_of(n), place(n.workplace.as_deref()).0)
        });
        let all: Vec<String> = head.into_iter().chain(others).collect();
        if all.is_empty() {
            return String::new();
        }
        format!(
            " Comme tout le monde ici, tu connais de nom et de vue ceux qui comptent au village : {}. Tu sais qui fait \
             quoi, et tu n'inventes personne d'autre à ces postes.",
            all.join(" ; ")
        )
    }

    /// The questions about them they answer with no model.
    pub fn answers(&self, me: Me) -> Vec<Dialogue> {
        let mut out = Vec::new();
        let mine = || ("C'est moi.".to_string(), "That's me.".to_string());
        if let Some((title, name)) = &self.head {
            let title = titled(title);
            let plain = normalize(title);
            let words = |more: &[&str], join: fn(&str) -> Vec<String>, whole: &[&str]| -> Vec<String> {
                let asked = std::iter::once(plain.as_str()).chain(more.iter().copied()).flat_map(join);
                asked.chain(whole.iter().map(|w| w.to_string())).collect()
            };
            let (fr, en) = match me {
                Me::Head => mine(),
                Me::Citizen(_) => (
                    format!("C'est {name} qui commande ici. {title}."),
                    format!("{name} runs this place. {title}, that's the title."),
                ),
            };
            out.extend(answer(
                "who_head".into(),
                (words(&HEAD_FR, french, &RULES_FR), fr.clone()),
                (words(&HEAD_EN, english, &RULES_EN), en.clone()),
            ));
            let name = normalize(name);
            out.extend(answer("who_head_name".into(), (french(&name), fr), (english(&name), en)));
        }
        for (i, n) in self.notables.iter().enumerate() {
            let name = self.name_of(n);
            let ((title, title_en), (at, at_en)) = (office(n), place(n.workplace.as_deref()));
            let myself = me == Me::Citizen(n.citizen);
            let (fr, en) = if myself {
                mine()
            } else {
                (format!("{title} ? C'est {name}{at}."), format!("{title_en}? That's {name}{at_en}."))
            };
            let asked = normalize(if n.title.is_empty() { &n.company } else { &n.title });
            out.extend(answer(format!("who_{i}"), (french(&asked), fr), (english(&asked), en)));
            let (fr, en) =
                if myself { mine() } else { (format!("{name} ? {title}{at}."), format!("{name}? {title_en}{at_en}.")) };
            let asked = normalize(&name);
            out.extend(answer(format!("who_{i}_name"), (french(&asked), fr), (english(&asked), en)));
        }
        out
    }
}

fn titled(title: &str) -> &str {
    if title.is_empty() {
        USUAL_HEAD
    } else {
        title
    }
}

/// What they are, in French and in English (a title stays as its power has it).
fn office(n: &Notable) -> (String, String) {
    match (n.title.as_str(), n.company.as_str()) {
        (t, "") => (t.to_string(), t.to_string()),
        ("", c) => (format!("À la tête de l'entreprise {c}"), format!("Head of {c}")),
        (t, c) => (format!("{t} chez {c}"), format!("{t} at {c}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::{Dialogues, Line, Outcome};

    fn village() -> Village {
        let lent = Lent::from_value(&json!({ "c": 1, "v": "v", "s": 4242, "p": [
            { "c": 7, "g": "f", "t": "Second", "k": "town_hall" },
            { "c": 9, "g": "m", "t": "Généralissime", "n": "ARES Mining" },
            { "c": 10, "g": "m" },
        ] }))
        .unwrap();
        assert_eq!(Lent::from_value(&lent.to_value()), Some(lent.clone()), "kept");
        let mut all = Directory::new();
        all.entry("v".into()).or_default().head = Some(("Directeur de site".into(), "Elvis Berg".into()));
        Village::learn(&mut all, &lent);
        all.remove("v").unwrap()
    }

    fn said(me: Me, text: &str, lang: Option<&str>) -> Option<String> {
        let mut talks = Dialogues::new(village().answers(me));
        match talks.heard_in("p", text, lang, std::time::Instant::now(), &Default::default()) {
            Outcome::Reply { line: Line::Exact(s), ended: true, .. } => Some(s),
            _ => None,
        }
    }

    #[test]
    fn anybody_tells_who_is_who_with_no_model() {
        let second = citizen::name_of(4242, 7, true);
        let who = Me::Citizen(1);
        assert_eq!(said(who, "Qui est le Second ?", None), Some(format!("Second ? C'est {second}, à la mairie.")));
        assert_eq!(
            said(who, &format!("tu connais {second} ?"), None),
            Some(format!("{second} ? Second, à la mairie."))
        );
        assert!(said(who, "Je voudrais parler au directeur", None).unwrap().contains("Elvis Berg"));
        assert!(said(who, "Qui commande ici ?", None).unwrap().contains("Elvis Berg"));
        assert!(said(who, "où est le généralissime ?", None).unwrap().contains("chez ARES Mining"));
        assert_eq!(
            said(who, "Where is the Second?", Some("en")),
            Some(format!("Second? That's {second}, at the town hall."))
        );
        for other in ["attends une seconde", "Qui es-tu ?", "tu travailles où ?", "je suis le second du convoi"] {
            assert_eq!(said(who, other, None), None, "{other}");
        }
    }

    #[test]
    fn each_knows_the_others_and_that_they_are_themselves() {
        let v = village();
        let second = citizen::name_of(4242, 7, true);
        assert!(v.told(Me::Citizen(1)).contains(&format!("{second} (Second, à la mairie)")));
        assert!(!v.told(Me::Citizen(7)).contains(&second) && v.told(Me::Citizen(7)).contains("Elvis Berg"));
        assert!(v.told(Me::Head).contains(&second) && !v.told(Me::Head).contains("Elvis Berg"));
        assert_eq!(said(Me::Citizen(7), "qui est le second ?", None).as_deref(), Some("C'est moi."));
        assert_eq!(said(Me::Head, "qui est le chef ?", None).as_deref(), Some("C'est moi."));
        assert_eq!(Village::default().told(Me::Citizen(1)), "", "nobody known: nothing said");
    }
}
