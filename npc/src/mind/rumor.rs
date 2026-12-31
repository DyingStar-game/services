//! Gossip among the characters of one village (`DyingStar-LLM-recommandations.md` P5): what a character
//! sees a player do (a kind word, an insult, a friendship, a gift) travels to the other characters of the
//! same village, after a delay, as a rumor. It is computed here, with no model, and bounded: a short life,
//! a few rumors, one per player and kind for each teller, and **second-hand weight**: a rumor moves the
//! hearer's feeling by less than a third of what seeing it would.
//!
//! Within one client only: a character another client plays never hears it (no service carries it yet).

use std::{
    collections::HashSet,
    sync::Mutex,
    time::{Duration, Instant},
};

use uuid::Uuid;

/// A rumor starts to spread this long after the event: news takes time to cross a village.
pub const DELAY: Duration = Duration::from_secs(120);
/// To those who are close to nobody who knows it (`client::ties`), it comes this long after.
pub const FAR_DELAY: Duration = Duration::from_secs(20 * 60);
/// A rumor is forgotten after this.
pub const LIFE: Duration = Duration::from_secs(6 * 3600);
/// Rumors kept in all.
const MAX: usize = 100;
/// Rumors told to a character in one turn.
pub const PER_TURN: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A kind word.
    Kind,
    /// An insult, a threat.
    Rude,
    /// A friendship made.
    Friend,
    /// A gift of money.
    Gift,
    /// Something they said of themselves, worth a note ([`Rumors::repeat`]).
    Word,
}

impl Kind {
    /// What the hearer's feeling moves by (`mind::affinity`), at second hand.
    pub fn weight(self) -> i64 {
        match self {
            Self::Kind => 1,
            Self::Rude => -2,
            Self::Friend => 2,
            Self::Gift => 2,
            Self::Word => 0,
        }
    }

    /// The rumor as the model is told it, never as a fact.
    pub fn line(self, who: &str) -> String {
        match self {
            Self::Kind => format!("on raconte au village que {who} a été aimable avec quelqu'un"),
            Self::Rude => format!("on raconte au village que {who} s'en est pris à quelqu'un"),
            Self::Friend => format!("on raconte au village que {who} s'est fait un ami"),
            Self::Gift => format!("on raconte au village que {who} a reçu un don d'argent"),
            Self::Word => format!("on a parlé de {who} au village"),
        }
    }
}

#[derive(Debug, Clone)]
struct Rumor {
    kind: Kind,
    /// The player it is about, and the name told.
    about: String,
    name: String,
    /// What is repeated of them ([`Kind::Word`]), else empty.
    words: String,
    village: String,
    teller: Uuid,
    at: Instant,
    heard_by: HashSet<Uuid>,
}

/// What a character hears.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub kind: Kind,
    pub about: String,
    pub name: String,
    pub words: String,
    /// Who told it, as the hearer calls them (« ta sœur Mei »): one they are close to.
    pub from: Option<String>,
}

impl Heard {
    /// The rumor as the model is told it. What somebody said of themselves is only ever repeated to them.
    pub fn line(&self) -> String {
        let clean = crate::llm::validate::sanitize_text;
        if self.kind == Kind::Word {
            // « elle »: a small model tells it of somebody else otherwise (« on dit qu'un inconnu a perdu son badge »).
            return format!(
                "Tu as entendu parler de la personne qui te parle. {} t'a dit : {}.",
                self.from.as_deref().map_or("Un voisin".into(), |f| capital(&clean(f))),
                crate::llm::memory::said_of_her(&clean(&self.words))
            );
        }
        let rumor = self.kind.line(&clean(&self.name));
        let from = self.from.as_deref().map(|f| format!(", et c'est {} qui te l'a dit", clean(f))).unwrap_or_default();
        format!("Ouï-dire : {rumor}{from} (une rumeur, pas un fait : ne l'affirme pas).")
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[derive(Default)]
pub struct Rumors(Mutex<Vec<Rumor>>);

impl Rumors {
    /// `teller` saw `kind` of `about` in `village`. A newer sight of the same replaces the older.
    pub fn spread(&self, teller: Uuid, village: &str, about: &str, name: &str, kind: Kind) {
        self.spread_at(teller, village, about, name, kind, Instant::now());
    }

    /// `teller` repeats what `about` said of themselves, as they noted it.
    pub fn repeat(&self, teller: Uuid, village: &str, about: &str, words: &str) {
        self.add(teller, village, about, "", Kind::Word, words, Instant::now());
    }

    pub fn spread_at(&self, teller: Uuid, village: &str, about: &str, name: &str, kind: Kind, now: Instant) {
        self.add(teller, village, about, name, kind, "", now);
    }

    #[allow(clippy::too_many_arguments)]
    fn add(&self, teller: Uuid, village: &str, about: &str, name: &str, kind: Kind, words: &str, now: Instant) {
        if village.is_empty() || about.is_empty() {
            return;
        }
        let mut all = self.0.lock().unwrap();
        all.retain(|r| now.saturating_duration_since(r.at) < LIFE);
        all.retain(|r| !(r.teller == teller && r.about == about && r.kind == kind));
        if all.len() >= MAX {
            all.remove(0);
        }
        all.push(Rumor {
            kind,
            about: about.into(),
            name: name.chars().take(40).collect(),
            words: words.chars().take(160).collect(),
            village: village.into(),
            teller,
            at: now,
            heard_by: HashSet::from([teller]),
        });
    }

    /// What `listener`, in `village`, hears now about `player` (and only him): the rumors old enough, of its
    /// village, told by someone else, not heard yet. Each is heard once. `close`: whom the listener is close to, and how
    /// they call them; what one of them knows comes sooner ([`DELAY`]) than what anybody else does ([`FAR_DELAY`]).
    pub fn hear(&self, listener: Uuid, village: &str, player: &str, close: &[(Uuid, String)]) -> Vec<Heard> {
        self.hear_at(listener, village, player, close, Instant::now())
    }

    pub fn hear_at(
        &self,
        listener: Uuid,
        village: &str,
        player: &str,
        close: &[(Uuid, String)],
        now: Instant,
    ) -> Vec<Heard> {
        if village.is_empty() {
            return Vec::new();
        }
        let mut all = self.0.lock().unwrap();
        all.retain(|r| now.saturating_duration_since(r.at) < LIFE);
        let mut out = Vec::new();
        for r in all.iter_mut() {
            if out.len() >= PER_TURN {
                break;
            }
            let from = close.iter().find(|(id, _)| *id != listener && r.heard_by.contains(id)).map(|(_, n)| n.clone());
            let delay = if from.is_some() { DELAY } else { FAR_DELAY };
            if r.village == village
                && r.about == player
                && now.saturating_duration_since(r.at) >= delay
                && r.heard_by.insert(listener)
            {
                out.push(Heard {
                    kind: r.kind,
                    about: r.about.clone(),
                    name: r.name.clone(),
                    words: r.words.clone(),
                    from,
                });
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_somebody_said_of_themselves_is_repeated_to_them_alone() {
        let (r, t0) = (Rumors::default(), Instant::now());
        let (karl, mei) = (Uuid::from_u128(1), Uuid::from_u128(2));
        r.add(karl, "H", "alice", "", Kind::Word, "cherche un camion rouge", t0);
        let later = t0 + FAR_DELAY;
        assert!(r.hear_at(mei, "H", "bob", &[], later).is_empty(), "nobody else is told of it");
        let heard = r.hear_at(mei, "H", "alice", &[], later);
        assert!(heard[0].line().contains("cherche un camion rouge"), "{}", heard[0].line());
        assert!(r.hear_at(mei, "H", "alice", &[], later).is_empty(), "once");
    }

    fn ids() -> (Uuid, Uuid, Uuid) {
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
    }

    #[test]
    fn a_rumor_crosses_the_village_after_its_delay_and_is_heard_once() {
        let (karl, ana, bob) = ids();
        let r = Rumors::default();
        let t0 = Instant::now();
        r.spread_at(karl, "Halcyon", "alice", "Alice", Kind::Kind, t0);
        assert!(r.hear_at(ana, "Halcyon", "alice", &[], t0 + Duration::from_secs(10)).is_empty(), "news takes time");
        let heard = r.hear_at(ana, "Halcyon", "alice", &[], t0 + FAR_DELAY);
        assert_eq!(
            heard,
            vec![Heard {
                kind: Kind::Kind,
                about: "alice".into(),
                name: "Alice".into(),
                words: String::new(),
                from: None
            }]
        );
        assert!(r.hear_at(ana, "Halcyon", "alice", &[], t0 + FAR_DELAY * 2).is_empty(), "once each");
        assert_eq!(r.hear_at(bob, "Halcyon", "alice", &[], t0 + FAR_DELAY).len(), 1, "another character hears it too");
    }

    #[test]
    fn it_goes_by_those_who_are_close_first_and_they_are_named() {
        let (karl, ana, bob) = ids();
        let r = Rumors::default();
        let t0 = Instant::now();
        r.add(karl, "H", "alice", "", Kind::Word, "cherche un camion rouge", t0);
        assert!(
            r.hear_at(bob, "H", "alice", &[(ana, "ton amie Ana".into())], t0 + DELAY).is_empty(),
            "she knows nothing"
        );
        let heard = r.hear_at(ana, "H", "alice", &[(karl, "ton frère Karl".into())], t0 + DELAY);
        assert!(heard[0].line().contains("Ton frère Karl t'a dit : "), "{}", heard[0].line());
        let heard = r.hear_at(bob, "H", "alice", &[(ana, "ton amie Ana".into())], t0 + DELAY);
        assert_eq!(heard[0].from.as_deref(), Some("ton amie Ana"), "from one to the next");
    }

    #[test]
    fn a_rumor_stays_in_its_village_and_about_its_player_and_the_teller_does_not_hear_it() {
        let (karl, ana, _) = ids();
        let r = Rumors::default();
        let t0 = Instant::now();
        r.spread_at(karl, "Halcyon", "alice", "Alice", Kind::Rude, t0);
        let later = t0 + FAR_DELAY;
        assert!(r.hear_at(ana, "Tarsis", "alice", &[], later).is_empty(), "another village");
        assert!(r.hear_at(ana, "Halcyon", "bob", &[], later).is_empty(), "another player");
        assert!(r.hear_at(karl, "Halcyon", "alice", &[], later).is_empty(), "he saw it himself");
        assert!(r.hear_at(ana, "", "alice", &[], later).is_empty(), "no known village: no gossip");
    }

    #[test]
    fn rumors_are_bounded_in_life_in_number_and_per_teller() {
        let (karl, ana, _) = ids();
        let r = Rumors::default();
        let t0 = Instant::now();
        r.spread_at(karl, "H", "alice", "Alice", Kind::Kind, t0);
        r.spread_at(karl, "H", "alice", "Alice", Kind::Kind, t0 + Duration::from_secs(5));
        assert_eq!(r.len(), 1, "the newer sight of the same replaces the older");
        assert!(r.hear_at(ana, "H", "alice", &[], t0 + LIFE + FAR_DELAY).is_empty(), "forgotten after its life");
        for i in 0..300 {
            r.spread_at(karl, "H", &format!("p{i}"), "x", Kind::Gift, t0);
        }
        assert!(r.len() <= MAX);
    }

    #[test]
    fn a_character_hears_at_most_a_few_rumors_a_turn() {
        let (karl, ana, _) = ids();
        let r = Rumors::default();
        let t0 = Instant::now();
        for k in [Kind::Kind, Kind::Rude, Kind::Friend, Kind::Gift] {
            r.spread_at(karl, "H", "alice", "Alice", k, t0);
        }
        assert_eq!(r.hear_at(ana, "H", "alice", &[], t0 + FAR_DELAY).len(), PER_TURN);
        assert_eq!(r.hear_at(ana, "H", "alice", &[], t0 + FAR_DELAY).len(), 2, "the rest the next time");
    }

    #[test]
    fn second_hand_weighs_less_than_seen_first_hand() {
        use crate::mind::affinity::{KIND, PROMISE_KEPT, RUDE};
        assert!(Kind::Kind.weight() * 3 <= KIND + 2 && Kind::Kind.weight() > 0);
        assert!(Kind::Rude.weight().abs() * 3 <= RUDE.abs() + 1 && Kind::Rude.weight() < 0);
        assert!(Kind::Friend.weight() < PROMISE_KEPT / 2);
    }
}
