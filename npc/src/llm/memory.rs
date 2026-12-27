//! Mémoire du PNJ (lot 7), à deux niveaux :
//!
//! - **fil de conversation** (`Threads`) : les dernières répliques échangées avec
//!   chaque joueur, en mémoire, oubliées après un temps d'inactivité ;
//! - **mémoire longue** (`MemoryStore`) : notes courtes écrites par le modèle
//!   (`note` / outil `remember`), stockées en base, relues par importance puis
//!   récence. Pas de vecteurs : la quantité par PNJ reste faible.
//!
//! Tout ce qui est relu est du texte écrit par le modèle à partir de ce que dit
//! un joueur : donc **non fiable**. Il est rendu comme donnée, jamais comme
//! instruction (cf. `harness::build_messages`).

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::LlmError;

/// Longueur maximale d'une note (caractères) ; au-delà, elle est tronquée.
pub const MAX_NOTE_CHARS: usize = 200;
/// Souvenirs relus par tour.
pub const RECALL_LIMIT: usize = 6;
/// Souvenirs gardés par PNJ ; les moins importants et plus anciens sautent d'abord.
pub const KEEP_PER_NPC: i64 = 200;

/// Une note à écrire.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryNote {
    pub text: String,
    /// 1 (anecdote) à 5 (essentiel).
    pub importance: u8,
}

/// Un souvenir relu.
#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub at: OffsetDateTime,
    pub subject_name: Option<String>,
    pub note: String,
    pub importance: u8,
}

#[async_trait]
pub trait MemoryStore: Send + Sync {
    /// Souvenirs utiles pour parler à `subject` : ceux qui le concernent et les
    /// généraux, les plus importants puis les plus récents d'abord.
    async fn recall(&self, npc: Uuid, subject: Option<&str>, limit: usize) -> Result<Vec<Memory>, LlmError>;

    async fn remember(
        &self,
        npc: Uuid,
        subject: Option<(&str, Option<&str>)>,
        note: &MemoryNote,
    ) -> Result<(), LlmError>;

    /// The older notes about `subject` to sum up, as `(id, note)`, oldest first: those past
    /// the `keep` newest, when there are more than `above` of them. Nothing by default.
    async fn old_notes(
        &self,
        _npc: Uuid,
        _subject: &str,
        _above: usize,
        _keep: usize,
    ) -> Result<Vec<(i64, String)>, LlmError> {
        Ok(Vec::new())
    }

    /// One more turn spoken to `player` (for the character's measures, R32): `fallback` when the model could not
    /// answer. Nothing by default.
    async fn note_turn(&self, _npc: Uuid, _player: &str, _version: &str, _fallback: bool) {}

    /// One note in place of `ids`, as important as the most important of them, dated as the
    /// newest of them. Nothing by default.
    async fn replace_notes(&self, _npc: Uuid, _ids: &[i64], _note: &str) -> Result<(), LlmError> {
        Ok(())
    }
}

/// « il y a 3 min », « il y a 2 h », « il y a 4 j ».
pub fn age_label(then: OffsetDateTime, now: OffsetDateTime) -> String {
    let s = (now - then).whole_seconds().max(0);
    match s {
        0..=59 => "à l'instant".to_string(),
        60..=3599 => format!("il y a {} min", s / 60),
        3600..=86_399 => format!("il y a {} h", s / 3600),
        _ => format!("il y a {} j", s / 86_400),
    }
}

/// Said before the notes when some are about who is speaking: without it, the small model does not make the link
/// (« je ne te connais pas, mais je me souviens d'un camion rouge »).
pub const MET: &str = "tu as déjà rencontré la personne qui te parle, et voici ce que tu retiens d'elle";

/// Lignes de souvenirs prêtes pour le prompt.
pub fn render_memories(memories: &[Memory], now: OffsetDateTime) -> Vec<String> {
    memories
        .iter()
        .map(|m| {
            let note = super::validate::sanitize_text(&m.note);
            // Where a note comes from: what a player said is not a fact, and the model sees whose word it is.
            let told = match m.subject_name.as_deref().map(super::validate::sanitize_text).filter(|n| !n.is_empty()) {
                // Noted as it was said, « je cherche un camion » would be the NPC's own search.
                Some(who) if in_first_person(&note) && third_person(&note).is_some() => {
                    format!("{who} {}", third_person(&note).unwrap_or_default())
                }
                Some(who) if in_first_person(&note) => {
                    let note = note.replace(['«', '»'], "");
                    format!("{who} t'a dit de soi : « {} » (c'est {who}, pas toi)", note.trim())
                }
                Some(who) => format!("d'après {who} : {note}"),
                None => note,
            };
            format!("({}) {told}", age_label(m.at, now))
        })
        .collect()
}

/// A note on somebody, told of them as « elle » (the person): « Un inconnu a perdu son badge » -> « elle a perdu son badge ».
pub fn said_of_her(note: &str) -> String {
    const WHO: [&str; 10] = [
        "un inconnu ",
        "une inconnue ",
        "l'inconnu ",
        "un joueur ",
        "le joueur ",
        "la joueuse ",
        "un client ",
        "une personne ",
        "la personne ",
        "quelqu'un ",
    ];
    let note = note.trim().trim_end_matches('.');
    let told = third_person(note).unwrap_or_else(|| note.to_string());
    let low = told.to_lowercase().replace('’', "'");
    if let Some(rest) = WHO.iter().find_map(|w| low.starts_with(w).then(|| told.chars().skip(w.chars().count()))) {
        return format!("elle {}", rest.collect::<String>());
    }
    // « cherche un camion rouge »: a verb first; a capital is a name, or a sentence of its own.
    if told.starts_with(char::is_lowercase) {
        return format!("elle {told}");
    }
    told
}

/// « je cherche mon camion » as said of someone else: « cherche son camion ». `None` when the verb is not known: most
/// French verbs in -e are written the same, the usual others are listed.
fn third_person(note: &str) -> Option<String> {
    const OTHERS: [(&str, &str); 18] = [
        ("suis", "est"),
        ("ai", "a"),
        ("vais", "va"),
        ("veux", "veut"),
        ("viens", "vient"),
        ("peux", "peut"),
        ("fais", "fait"),
        ("dois", "doit"),
        ("sais", "sait"),
        ("vis", "vit"),
        ("conduis", "conduit"),
        ("pars", "part"),
        ("reviens", "revient"),
        ("connais", "connaît"),
        ("dors", "dort"),
        ("attends", "attend"),
        ("vends", "vend"),
        ("perds", "perd"),
    ];
    let note = note.replace('’', "'");
    let (first, rest) = note.split_once([' ', '\''])?;
    if !["je", "j"].contains(&first.to_lowercase().as_str()) {
        return None;
    }
    // « m'appelle », « ne trouve pas »: what stands before the verb.
    let (before, rest) = [("m'", "s'"), ("me ", "se "), ("ne ", "ne "), ("n'", "n'")]
        .iter()
        .find_map(|(mine, theirs)| Some((*theirs, rest.strip_prefix(mine)?)))
        .unwrap_or(("", rest));
    let (verb, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let verb = match OTHERS.iter().find(|(mine, _)| *mine == verb) {
        Some((_, theirs)) => theirs,
        None if verb.ends_with('e') => verb,
        None => return None,
    };
    let rest: Vec<&str> = rest
        .split(' ')
        .map(|w| match w {
            "mon" => "son",
            "ma" => "sa",
            "mes" => "ses",
            "moi" => "soi",
            w => w,
        })
        .collect();
    // A second « je », or « me »: too much to put right word by word.
    let mine = |w: &&str| ["je", "me"].contains(w) || w.starts_with("j'") || w.starts_with("m'");
    (!rest.iter().any(mine)).then(|| format!("{before}{verb} {}", rest.join(" ")).trim_end().to_string())
}

/// Whether whoever said `note` spoke of themselves, in the languages the game is played in.
fn in_first_person(note: &str) -> bool {
    const MINE: [&str; 12] = ["je", "j", "moi", "mon", "ma", "mes", "me", "m", "i", "my", "yo", "mi"];
    let first = note.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or_default();
    MINE.contains(&first.to_lowercase().as_str())
}

/// Une ligne du fil de conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryLine {
    /// Réplique du joueur interlocuteur.
    Player(String),
    /// Réplique du PNJ.
    Npc(String),
    /// Ce que le PNJ a fait (ex. « tu l'as emmené vers vehicule »).
    Event(String),
}

struct Thread {
    lines: VecDeque<HistoryLine>,
    last: Instant,
}

/// Fils de conversation, un par joueur.
pub struct Threads {
    max_lines: usize,
    idle: Duration,
    by_player: Mutex<HashMap<String, Thread>>,
}

impl Threads {
    pub fn new(max_lines: usize, idle: Duration) -> Self {
        Self { max_lines, idle, by_player: Mutex::default() }
    }

    /// Le fil actuel avec ce joueur, du plus ancien au plus récent ; vide s'il
    /// est resté inactif trop longtemps.
    pub fn history(&self, player: &str, now: Instant) -> Vec<HistoryLine> {
        let mut map = self.by_player.lock().unwrap();
        match map.get(player) {
            Some(t) if now.duration_since(t.last) <= self.idle => t.lines.iter().cloned().collect(),
            Some(_) => {
                map.remove(player);
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    pub fn push(&self, player: &str, line: HistoryLine, now: Instant) {
        let mut map = self.by_player.lock().unwrap();
        let t = map.entry(player.to_string()).or_insert_with(|| Thread { lines: VecDeque::new(), last: now });
        if now.duration_since(t.last) > self.idle {
            t.lines.clear();
        }
        t.last = now;
        t.lines.push_back(line);
        while t.lines.len() > self.max_lines {
            t.lines.pop_front();
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// `(uuid du sujet, nom du sujet, note)`.
    pub type Row = (Option<String>, Option<String>, MemoryNote);

    /// Faux magasin en mémoire.
    #[derive(Default)]
    pub struct FakeStore {
        pub rows: Mutex<Vec<Row>>,
        pub fail: bool,
    }

    #[async_trait]
    impl MemoryStore for FakeStore {
        async fn recall(&self, _npc: Uuid, subject: Option<&str>, limit: usize) -> Result<Vec<Memory>, LlmError> {
            if self.fail {
                return Err(LlmError::Store("panne".into()));
            }
            let mut out: Vec<Memory> = self
                .rows
                .lock()
                .unwrap()
                .iter()
                .filter(|(s, _, _)| s.is_none() || s.as_deref() == subject)
                .map(|(_, name, n)| Memory {
                    at: OffsetDateTime::now_utc(),
                    subject_name: name.clone(),
                    note: n.text.clone(),
                    importance: n.importance,
                })
                .collect();
            out.sort_by_key(|m| std::cmp::Reverse(m.importance));
            out.truncate(limit);
            Ok(out)
        }

        async fn remember(
            &self,
            _npc: Uuid,
            subject: Option<(&str, Option<&str>)>,
            note: &MemoryNote,
        ) -> Result<(), LlmError> {
            if self.fail {
                return Err(LlmError::Store("panne".into()));
            }
            self.rows.lock().unwrap().push((
                subject.map(|(u, _)| u.to_string()),
                subject.and_then(|(_, n)| n.map(str::to_string)),
                note.clone(),
            ));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_told_of_the_person_it_is_about() {
        assert_eq!(said_of_her("Un inconnu a perdu son badge."), "elle a perdu son badge");
        assert_eq!(said_of_her("cherche un camion rouge"), "elle cherche un camion rouge");
        assert_eq!(said_of_her("Je cherche mon camion"), "elle cherche son camion");
        assert_eq!(said_of_her("Alice est pilote"), "Alice est pilote");
    }

    #[test]
    fn age_labels() {
        let now = OffsetDateTime::now_utc();
        assert_eq!(age_label(now, now), "à l'instant");
        assert_eq!(age_label(now - time::Duration::minutes(5), now), "il y a 5 min");
        assert_eq!(age_label(now - time::Duration::hours(3), now), "il y a 3 h");
        assert_eq!(age_label(now - time::Duration::days(2), now), "il y a 2 j");
        assert_eq!(age_label(now + time::Duration::hours(1), now), "à l'instant", "pas de futur");
    }

    #[test]
    fn rendered_memories_are_single_clean_lines() {
        let now = OffsetDateTime::now_utc();
        let m = Memory { at: now, subject_name: None, note: "Alice\ncherche  un\u{7}véhicule".into(), importance: 3 };
        assert_eq!(render_memories(&[m], now), ["(à l'instant) Alice cherche un véhicule"]);
    }

    #[test]
    fn a_note_says_whose_word_it_is() {
        let now = OffsetDateTime::now_utc();
        let said =
            Memory { at: now, subject_name: Some("Alice\n".into()), note: "tu me dois 500".into(), importance: 3 };
        let own = Memory { at: now, subject_name: None, note: "j'ai tenu ma promesse".into(), importance: 3 };
        assert_eq!(
            render_memories(&[said, own], now),
            ["(à l'instant) d'après Alice : tu me dois 500", "(à l'instant) j'ai tenu ma promesse"]
        );
    }

    #[test]
    fn what_a_player_said_of_themselves_is_not_the_npcs() {
        let now = OffsetDateTime::now_utc();
        let said = |note: &str| {
            let m = Memory { at: now, subject_name: Some("Alice".into()), note: note.into(), importance: 3 };
            render_memories(&[m], now).remove(0)
        };
        assert_eq!(said("je cherche un camion rouge"), "(à l'instant) Alice cherche un camion rouge");
        assert_eq!(said("J'ai perdu mon badge"), "(à l'instant) Alice a perdu son badge");
        assert_eq!(said("je m’appelle Damien"), "(à l'instant) Alice s'appelle Damien");
        assert_eq!(said("je suis pilote"), "(à l'instant) Alice est pilote");
        assert_eq!(
            said("je pense que je reviendrai"),
            "(à l'instant) Alice t'a dit de soi : « je pense que je reviendrai » (c'est Alice, pas toi)"
        );
        assert!(said("I'm looking for a truck").contains("t'a dit de soi"));
        assert_eq!(said("jeune pilote de camion"), "(à l'instant) d'après Alice : jeune pilote de camion");
    }

    #[test]
    fn thread_keeps_the_last_lines_per_player() {
        let t = Threads::new(3, Duration::from_secs(60));
        let now = Instant::now();
        for i in 0..5 {
            t.push("a", HistoryLine::Player(format!("l{i}")), now);
        }
        t.push("b", HistoryLine::Npc("autre".into()), now);
        let h = t.history("a", now);
        assert_eq!(
            h,
            vec![HistoryLine::Player("l2".into()), HistoryLine::Player("l3".into()), HistoryLine::Player("l4".into())]
        );
        assert_eq!(t.history("b", now).len(), 1);
        assert!(t.history("nobody", now).is_empty());
    }

    #[test]
    fn thread_is_forgotten_after_the_idle_delay() {
        let t = Threads::new(10, Duration::from_secs(60));
        let t0 = Instant::now();
        t.push("a", HistoryLine::Player("salut".into()), t0);
        assert_eq!(t.history("a", t0 + Duration::from_secs(30)).len(), 1);
        assert!(t.history("a", t0 + Duration::from_secs(61)).is_empty());
        // Une nouvelle réplique après la pause repart d'un fil vide.
        t.push("a", HistoryLine::Player("ancien".into()), t0);
        t.push("a", HistoryLine::Player("nouveau".into()), t0 + Duration::from_secs(120));
        assert_eq!(t.history("a", t0 + Duration::from_secs(121)), vec![HistoryLine::Player("nouveau".into())]);
    }
}
