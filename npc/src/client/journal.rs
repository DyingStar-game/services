//! The journal of the villages: what really happened there lately, and is news to whoever lives in them. A convoy of
//! refugees and an officer's visit come from universesimulator, a storm from the siren its NPCs hear, a new holder of an
//! office from who is who (`client::who`). Asked « quoi de neuf ? », or about one of them, an NPC tells it with a written
//! line, with no model; the model is told the same.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, RwLock},
};

use serde::Serialize;
use serde_json::Value;

use crate::dialogue::story::News;

/// How long something is news (s).
pub const NEWS_S: i64 = 5 * 86_400;
/// Two sirens this close are one storm: each NPC of the village hears them.
const SAME_STORM_S: i64 = 2 * 3600;
/// As many are told to somebody who asks what is new.
const TOLD: usize = 2;
/// The hour of the village's day the game has a convoy pass at (`CrowdRules.CONVOY_HOUR`).
const CONVOY_HOUR: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Convoy,
    Inspection,
    Storm,
    Office,
}

impl Kind {
    pub const ALL: [(Self, &'static str); 4] =
        [(Self::Convoy, "convoy"), (Self::Inspection, "inspection"), (Self::Storm, "storm"), (Self::Office, "office")];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(k, _)| *k == self).map_or("", |(_, n)| n)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
    }

    /// The words that bring it up, in French and in English.
    fn words(self) -> &'static [&'static str] {
        match self {
            Self::Convoy => &["convoi", "réfugiés", "nouveaux arrivants", "convoy", "refugees", "newcomers"],
            Self::Inspection => &["inspection", "capo", "inspecteur", "inspector"],
            Self::Storm => &["tempête", "sirène", "storm", "siren"],
            Self::Office => &[],
        }
    }
}

/// Something that happened, or is about to.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub village: String,
    pub kind: Kind,
    /// Which one: the convoy's number, the title of the office… The same one told again takes its place.
    pub id: String,
    /// Unix seconds. 0 for the holder of an office who was there when the journal began: no news.
    pub at: i64,
    /// When it is over (an inspection), else `at`.
    pub to: i64,
    /// Whom it is about (an office).
    pub name: String,
}

impl Entry {
    /// The storm is over `village`.
    pub fn storm(village: &str, now: i64) -> Self {
        let id = now.to_string();
        Self { village: village.into(), kind: Kind::Storm, id, at: now, to: now, name: String::new() }
    }

    /// `name` holds the office `title`.
    pub fn office(village: &str, title: &str, name: &str, now: i64) -> Self {
        Self { village: village.into(), kind: Kind::Office, id: title.into(), at: now, to: now, name: name.into() }
    }

    fn is_news(&self, now: i64) -> bool {
        self.at > 0 && now - self.to < NEWS_S
    }

    /// In French and in English.
    pub fn told(&self, now: i64) -> (String, String) {
        let (when, when_en) = ago(now - self.to);
        let (soon, soon_en) = ahead(self.at - now);
        let of = |fr: String, en: String| (fr, en);
        match self.kind {
            Kind::Convoy if now < self.at => of(
                format!("Un convoi de réfugiés est attendu {soon}. Il en amène, et il en remmène."),
                format!("A refugee convoy is due {soon_en}. It brings some, and takes some away."),
            ),
            Kind::Convoy => of(
                format!("Un convoi de réfugiés est passé {when}. Il y a de nouvelles têtes au dortoir, et d'autres sont parties."),
                format!("A refugee convoy came through {when_en}. New faces in the dormitory, and others are gone."),
            ),
            Kind::Inspection if now < self.at => of(
                "On attend un capo d'ARES Security, alors tiens-toi bien.".into(),
                "An ARES Security capo is on the way, so behave.".into(),
            ),
            Kind::Inspection if now < self.to => of(
                "Un capo d'ARES Security inspecte le village. Fais attention à ce que tu dis.".into(),
                "An ARES Security capo is inspecting the village. Mind what you say.".into(),
            ),
            Kind::Inspection => of(
                format!("Un capo d'ARES Security a inspecté le village {when}. Tout le monde filait droit."),
                format!("An ARES Security capo inspected the village {when_en}. Everybody walked the line."),
            ),
            Kind::Storm => of(
                format!("On a pris une tempête de poussière {when}. Tout le monde a couru aux abris."),
                format!("A dust storm hit us {when_en}. Everybody ran for shelter."),
            ),
            Kind::Office => of(
                format!("Il y a du changement : c'est {} le {} maintenant.", self.name, self.id),
                format!("There's been a change: {} is the {} now.", self.name, self.id),
            ),
        }
    }
}

fn ago(s: i64) -> (&'static str, &'static str) {
    match s / 3600 {
        h if h < 1 => ("il y a peu", "a moment ago"),
        h if h < 12 => ("il y a quelques heures", "a few hours ago"),
        h if h < 36 => ("hier", "yesterday"),
        _ => ("il y a quelques jours", "a few days ago"),
    }
}

fn ahead(s: i64) -> (&'static str, &'static str) {
    match s / 3600 {
        h if h < 2 => ("d'un moment à l'autre", "any moment now"),
        h if h < 12 => ("dans quelques heures", "in a few hours"),
        h if h < 36 => ("demain", "tomorrow"),
        _ => ("dans deux jours", "in two days"),
    }
}

/// What time it is in a village: the hour, and how many its day has.
#[derive(Debug, Clone, Copy)]
pub struct VillageTime {
    pub hour: f64,
    pub rotation_h: f64,
}

/// When the game has the convoy of `at` pass: at its hour of the village's day that moment is in.
fn passes(at: i64, now: i64, time: Option<VillageTime>, shift_h: f64) -> i64 {
    let Some(t) = time.filter(|t| t.rotation_h > 0.0) else { return at };
    let of_24 = t.rotation_h / 24.0;
    let hour = (t.hour + (at - now) as f64 / 3600.0 + shift_h * of_24).rem_euclid(t.rotation_h);
    at + ((CONVOY_HOUR * of_24 - hour) * 3600.0).round() as i64
}

/// Pure: what universesimulator says of a village (`VillageFacts`) that belongs in its journal.
pub fn of_facts(village: &str, facts: &Value, now: i64, time: Option<VillageTime>) -> Vec<Entry> {
    let entry =
        |kind, id: String, at: i64, to: i64| Entry { village: village.into(), kind, id, at, to, name: String::new() };
    let mut out = Vec::new();
    if let Some(c) = facts.pointer("/events/convoy").filter(|c| c.is_object()) {
        if let (Some(at), Some(n)) = (c["at"].as_i64(), c["number"].as_i64()) {
            let at = passes(at, now, time, facts["hourShift"].as_f64().unwrap_or(0.0));
            out.push(entry(Kind::Convoy, n.to_string(), at, at));
        }
    }
    let inspection = facts.pointer("/events/inspection").and_then(Value::as_array);
    if let Some([from, to]) = inspection.map(Vec::as_slice) {
        if let (Some(from), Some(to)) = (from.as_i64(), to.as_i64()) {
            out.push(entry(Kind::Inspection, from.to_string(), from, to));
        }
    }
    out
}

/// What is told of one village now, the newest first.
fn news_of(entries: &[Entry], now: i64) -> Vec<News> {
    let mut recent: Vec<&Entry> = entries.iter().filter(|e| e.is_news(now)).collect();
    // What is going on or about to comes first, then the latest.
    recent.sort_by_key(|e| std::cmp::Reverse(e.to));
    let mut out: Vec<News> = Vec::new();
    for e in &recent {
        let id = format!("news_{}", e.kind.name());
        let (fr, en) = e.told(now);
        let mut about: Vec<String> = e.kind.words().iter().map(|w| w.to_string()).collect();
        if e.kind == Kind::Office {
            about.extend([format!("nouveau {}", e.id), format!("new {}", e.id)]);
        } else if out.iter().any(|n| n.id == id) {
            continue; // the last of its kind alone
        }
        out.push(News::new(id, about, fr, en));
    }
    let all: Vec<(String, String)> = recent.iter().take(TOLD).map(|e| e.told(now)).collect();
    let (fr, en) = if all.is_empty() {
        (
            "Rien de neuf. Le travail, la poussière, et ça recommence.".into(),
            "Nothing new. Work, dust, and again.".into(),
        )
    } else {
        let joined = |of: fn(&(String, String)) -> &str| all.iter().map(of).collect::<Vec<_>>().join(" ");
        (joined(|t| &t.0), joined(|t| &t.1))
    };
    out.push(News::new("news".into(), ASKED.iter().map(|w| w.to_string()).collect(), fr, en));
    out
}

/// How somebody asks what is new.
const ASKED: [&str; 14] = [
    "quoi de neuf",
    "du nouveau",
    "des nouvelles",
    "les nouvelles",
    "qu'est-ce qui se passe",
    "que se passe-t-il",
    "il se passe quoi",
    "qu'est-ce qui s'est passé",
    "what's new",
    "any news",
    "the news",
    "what's going on",
    "what's happening",
    "what happened",
];

/// What the villages tell, by village.
pub type Told = HashMap<String, Arc<Vec<News>>>;

#[derive(Default)]
pub struct Journal {
    entries: Mutex<Vec<Entry>>,
    told: RwLock<Told>,
    /// The villages' names, as universesimulator has them.
    pub names: RwLock<HashMap<String, String>>,
}

impl Journal {
    pub fn new(kept: Vec<Entry>, now: i64) -> Self {
        let j = Self { entries: Mutex::new(kept), ..Default::default() };
        j.refresh(now);
        j
    }

    /// Something happened. The entry to keep; none when it is known already.
    pub fn add(&self, mut e: Entry, now: i64) -> Option<Entry> {
        {
            let mut all = self.entries.lock().unwrap();
            let of_it = |x: &Entry| x.village == e.village && x.kind == e.kind;
            let known = all.iter().position(|x| of_it(x) && x.id == e.id);
            match (e.kind, known) {
                (Kind::Storm, _) if all.iter().any(|x| of_it(x) && (x.at - e.at).abs() < SAME_STORM_S) => return None,
                // Another holder is news; the first one known is not.
                (Kind::Office, Some(i)) if all[i].name == e.name => return None,
                (Kind::Office, None) => e.at = 0,
                // The clock drifts by some seconds between two readings.
                (_, Some(i)) if (all[i].at - e.at).abs() < 600 => return None,
                _ => {}
            }
            all.retain(|x| x.at == 0 || x.kind == Kind::Office || now - x.to < NEWS_S);
            all.retain(|x| !(x.village == e.village && x.kind == e.kind && x.id == e.id));
            all.push(e.clone());
        }
        self.refresh(now);
        Some(e)
    }

    /// Say it all anew: « hier » becomes « il y a quelques jours ».
    pub fn refresh(&self, now: i64) {
        let mut by_village: HashMap<String, Vec<Entry>> = HashMap::new();
        for e in self.entries.lock().unwrap().iter() {
            by_village.entry(e.village.clone()).or_default().push(e.clone());
        }
        *self.told.write().unwrap() =
            by_village.into_iter().map(|(v, all)| (v, Arc::new(news_of(&all, now)))).collect();
    }

    pub fn news(&self, village: &str) -> Arc<Vec<News>> {
        self.told.read().unwrap().get(village).cloned().unwrap_or_default()
    }

    /// The villages whose name is still to be asked.
    pub fn unnamed<'a>(&self, villages: impl Iterator<Item = &'a String>) -> Vec<String> {
        let names = self.names.read().unwrap();
        villages.filter(|v| !names.contains_key(*v)).cloned().collect()
    }

    /// What is news now, the latest first, for the narration.
    pub fn recent(&self, now: i64) -> Vec<Entry> {
        let mut all: Vec<Entry> = self.entries.lock().unwrap().iter().filter(|e| e.is_news(now)).cloned().collect();
        all.sort_by_key(|e| std::cmp::Reverse(e.at));
        all
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::dialogue::{Dialogues, Line, Outcome};

    const NOW: i64 = 1_800_000_000;
    const H: i64 = 3600;

    fn entry(kind: Kind, id: &str, at: i64, name: &str) -> Entry {
        Entry { village: "v".into(), kind, id: id.into(), at, to: at, name: name.into() }
    }

    fn said(j: &Journal, text: &str, lang: Option<&str>) -> Option<String> {
        let mut d = Dialogues::new(vec![]);
        d.story.news = j.news("v");
        match d.heard_in("p", text, lang, std::time::Instant::now(), &Default::default()) {
            Outcome::Reply { line: Line::Exact(s), ended: true, .. } => Some(s),
            Outcome::None => None,
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn what_happened_is_told_without_a_model_and_ages() {
        let j = Journal::new(vec![], NOW);
        assert_eq!(said(&j, "quoi de neuf ?", None), None, "a village nothing is known of: the usual talk");
        assert!(j.add(entry(Kind::Storm, "s", NOW - 10, ""), NOW).is_some());
        assert!(j.add(entry(Kind::Storm, "t", NOW + 60, ""), NOW).is_none(), "another NPC heard the same siren");
        assert!(j.add(entry(Kind::Convoy, "7", NOW + 20 * H, ""), NOW).is_some());
        assert!(j.add(entry(Kind::Convoy, "7", NOW + 20 * H + 5, ""), NOW).is_none());
        assert!(said(&j, "Alors, quoi de neuf ?", None).unwrap().contains("attendu demain"));
        assert!(said(&j, "Quoi de neuf ?", None).unwrap().contains("tempête"), "both");
        assert_eq!(
            said(&j, "and the storm?", Some("en")).unwrap(),
            "A dust storm hit us a moment ago. Everybody ran for shelter."
        );
        j.refresh(NOW + 40 * H);
        assert!(said(&j, "Et ce convoi ?", None).unwrap().contains("est passé hier"));
        assert!(said(&j, "la tempête ?", None).unwrap().contains("il y a quelques jours"));
        j.refresh(NOW + 30 * 24 * H);
        assert_eq!(said(&j, "Et ce convoi ?", None), None);
        assert!(said(&j, "du nouveau ?", None).unwrap().starts_with("Rien de neuf"));
        assert_eq!(said(&j, "Il fait beau", None), None);
    }

    #[test]
    fn a_new_holder_is_news_and_the_first_one_known_is_not() {
        let j = Journal::new(vec![], NOW);
        assert_eq!(j.add(entry(Kind::Office, "Second", NOW, "Mei Sato"), NOW).unwrap().at, 0);
        assert!(j.recent(NOW).is_empty());
        assert!(j.add(entry(Kind::Office, "Second", NOW, "Mei Sato"), NOW).is_none());
        assert!(j.add(entry(Kind::Office, "Second", NOW + H, "Idris Berg"), NOW + H).is_some());
        assert_eq!(j.recent(NOW + H).len(), 1);
        assert!(said(&j, "Qui est le nouveau second ?", None).unwrap().contains("Idris Berg"));
    }

    #[test]
    fn the_convoy_passes_at_the_villages_hour_and_not_when_the_simulator_drew_it() {
        let facts = json!({ "hourShift": 0, "events": { "inspection": [NOW - H, NOW + H],
            "convoy": { "at": NOW + 3 * H, "number": 1488, "share": 0.04, "until": NOW + 99 * H } } });
        // It is 5 o'clock of a day of 25 hours; drawn for 8, it passes at 10 (10.42 of 25).
        let time = VillageTime { hour: 5.0, rotation_h: 25.0 };
        let all = of_facts("v", &facts, NOW, Some(time));
        assert_eq!((all[0].kind, all[0].id.as_str(), all[0].at), (Kind::Convoy, "1488", NOW + 19_500));
        assert_eq!((all[1].kind, all[1].at, all[1].to), (Kind::Inspection, NOW - H, NOW + H));
        assert_eq!(of_facts("v", &facts, NOW, None)[0].at, NOW + 3 * H);
        assert!(of_facts("v", &json!({ "events": { "inspection": null, "convoy": null } }), NOW, None).is_empty());
        let j = Journal::new(all, NOW);
        assert!(said(&j, "il se passe quoi ?", None).unwrap().contains("inspecte le village"));
    }
}
