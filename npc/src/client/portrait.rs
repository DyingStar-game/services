//! What the narration writes over a character the game makes: a **portrait** of a notable (an office, an office
//! somewhere, one person), and the parts any character may have: the subjects it dodges, and what stays backstage.
//!
//! The game keeps their name, face, office and day; a portrait adds what they are like. A dodge is a written line, so
//! it holds with no model, and it is played before anything else hears the player. Nothing of the backstage ever goes
//! to a model nor to a player: the only thing that reads it is the studio.

use std::{collections::HashMap, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::{
    dialogue::{
        normalize,
        story::{self, StageDef, Story},
        Cond, Dialogue, Dialogues,
    },
    error::{NpcError, Result},
    llm::LlmConfig,
};

/// A subject the character does not talk about: said back when a player brings it up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dodge {
    /// Words or phrases that bring it up (`puits 7`, `sabotage`).
    pub about: Vec<String>,
    /// What it answers, word for word.
    pub say: String,
    /// The secret behind it, told to who earned it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal: Option<Reveal>,
}

/// A secret a player can earn: from then on the character tells them, and nobody else. For the narration only until
/// it is told.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reveal {
    /// Its name, for conditions anywhere (`knows.puits_7`) and for a lead to make it public (`world.puits_7`).
    pub id: String,
    /// What it takes (`trust >= 40`, `days >= 3`, `stage >= 2`).
    pub when: Vec<String>,
    /// What it says then, word for word.
    pub say: String,
}

/// For the narration only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backstage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// The office a character holds: « Greffier » at « M0001 », « Généralissime » at « ARES Mining ».
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Post {
    pub title: String,
    pub at: String,
    /// The village it heads, by its id.
    pub heads: Option<String>,
}

/// Whom a portrait is of: all that is given must fit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Of {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The village or the company of the office.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// One person, by name in the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portrait {
    pub format_version: u32,
    pub of: Of,
    /// Who they are, over what the game says of them: goes to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dodges: Vec<Dodge>,
    /// Their written dialogues.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogues: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backstage: Option<Backstage>,
    /// How their story goes with a player, step by step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arc: Vec<StageDef>,
}

const MAX_TOLD: usize = 2000;
const MAX_DODGES: usize = 30;
const MAX_SAY: usize = 300;

fn bad(m: impl Into<String>) -> NpcError {
    NpcError::BadRequest(m.into())
}

fn given(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

impl Portrait {
    pub fn parse(yaml: &str) -> Result<Self> {
        let p: Self = serde_yaml::from_str(yaml)?;
        if p.format_version != 1 {
            return Err(bad(format!("format_version {} is not supported (this client reads 1)", p.format_version)));
        }
        if given(&p.of.title).is_none() && given(&p.of.person).is_none() {
            return Err(bad("a portrait is of an office or of a person"));
        }
        if p.told.as_ref().is_some_and(|t| t.chars().count() > MAX_TOLD) {
            return Err(bad(format!("told: {MAX_TOLD} characters at most")));
        }
        check_dodges(&p.dodges)?;
        story::check(&p.arc)?;
        Ok(p)
    }

    /// Does it fit whoever holds `post` under this name?
    fn fits(&self, post: Option<&Post>, name: &str) -> bool {
        let same = |want: &Option<String>, is: Option<&str>| {
            given(want).is_none_or(|w| is.is_some_and(|i| normalize(w) == normalize(i)))
        };
        same(&self.of.title, post.map(|p| p.title.as_str()))
            && same(&self.of.at, post.map(|p| p.at.as_str()))
            && same(&self.of.person, Some(name))
    }

    /// The more precise it is, the later it is told: a person over an office somewhere, over an office.
    fn precision(&self) -> u8 {
        u8::from(given(&self.of.person).is_some()) * 2 + u8::from(given(&self.of.at).is_some())
    }
}

pub fn check_dodges(dodges: &[Dodge]) -> Result<()> {
    if dodges.len() > MAX_DODGES {
        return Err(bad(format!("{MAX_DODGES} dodged subjects at most")));
    }
    for d in dodges {
        if d.about.iter().all(|w| normalize(w).trim().is_empty()) {
            return Err(bad("a dodged subject needs the words that bring it up"));
        }
        if d.say.trim().is_empty() || d.say.chars().count() > MAX_SAY {
            return Err(bad(format!("what is said of a dodged subject: 1 to {MAX_SAY} characters")));
        }
        let Some(r) = &d.reveal else { continue };
        if !story::valid_id(&r.id) {
            return Err(bad("a secret's name: letters, digits and _, 64 at most"));
        }
        if r.when.is_empty() {
            return Err(bad(format!("secret '{}': say what it takes to be told it", r.id)));
        }
        for w in &r.when {
            Cond::parse(w)?;
        }
        if r.say.trim().is_empty() || r.say.chars().count() > MAX_SAY {
            return Err(bad(format!("what is said of a secret: 1 to {MAX_SAY} characters")));
        }
    }
    Ok(())
}

/// The dodges as dialogues of one line. `whose` keeps two sources apart. A secret comes before what hides it: for who
/// was told already, once all know, or for who earned it.
pub fn dodging(dodges: &[Dodge], whose: &str) -> Vec<Dialogue> {
    let line = |id: String, about: &[String], when: Vec<String>, say: &str, tells: Option<&str>| {
        let effects: HashMap<String, bool> =
            tells.map(|t| (format!("{}{t}", story::KNOWS), true)).into_iter().collect();
        let file = serde_json::json!({
            "format_version": 1,
            "id": id,
            "start": { "match": about, "node": "dodge", "when": when },
            "nodes": { "dodge": { "say": say, "end": true, "effects": effects } },
        });
        // Checked when it was kept: nothing here can fail but a file edited by hand.
        serde_json::from_value(file).ok().and_then(|f| Dialogue::from_file(f).ok()).map(Dialogue::passing)
    };
    let mut out = Vec::new();
    for (i, d) in dodges.iter().enumerate() {
        if let Some(r) = &d.reveal {
            let ways =
                [vec![format!("{}{}", story::KNOWS, r.id)], vec![format!("{}{}", story::WORLD, r.id)], r.when.clone()];
            for (k, when) in ways.into_iter().enumerate() {
                out.extend(line(format!("secret_{whose}_{i}_{k}"), &d.about, when, &r.say, Some(&r.id)));
            }
        }
        out.extend(line(format!("dodge_{whose}_{i}"), &d.about, Vec::new(), &d.say, None));
    }
    out
}

/// The story of a character: the steps of its arc, and the secrets it may tell.
pub fn story<'a>(arc: &[StageDef], dodges: impl Iterator<Item = &'a Dodge>) -> Story {
    let secrets = dodges.filter_map(|d| d.reveal.as_ref()).map(|r| (r.id.clone(), r.say.clone()));
    Story::new(arc, secrets.collect())
}

/// The portraits of whoever holds `post` under this name, the broadest first.
pub fn of<'a>(all: impl Iterator<Item = &'a Arc<Portrait>>, post: Option<&Post>, name: &str) -> Vec<Arc<Portrait>> {
    let mut out: Vec<Arc<Portrait>> = all.filter(|p| p.fits(post, name)).cloned().collect();
    out.sort_by_key(|p| p.precision());
    out
}

/// What the portraits say of them, after what the game does.
pub fn tell(cfg: &mut LlmConfig, portraits: &[Arc<Portrait>]) {
    for told in portraits.iter().filter_map(|p| given(&p.told)) {
        let persona = cfg.persona.get_or_insert_with(String::new);
        if !persona.is_empty() {
            persona.push(' ');
        }
        persona.push_str(told);
    }
}

/// `own` (the character's: its dialogues, dodges and arc) after the portraits' dodges, which hear a player first: the
/// most precise portrait's, then the others'.
pub fn talks(
    portraits: &[Arc<Portrait>],
    own: Vec<Dialogue>,
    (dodges, arc): (&[Dodge], &[StageDef]),
    all: impl Fn(&str) -> Option<Arc<Dialogue>>,
) -> Dialogues {
    let mut list: Vec<Dialogue> = Vec::new();
    for (i, p) in portraits.iter().enumerate().rev() {
        list.extend(dodging(&p.dodges, &format!("portrait{i}")));
    }
    for id in portraits.iter().rev().flat_map(|p| &p.dialogues) {
        list.extend(all(id).map(|d| d.as_ref().clone()));
    }
    list.extend(own);
    let mut talks = Dialogues::new(list);
    // One story at a time: its own, else that of the most precise portrait.
    let arcs = std::iter::once(arc).chain(portraits.iter().rev().map(|p| p.arc.as_slice()));
    let arc = arcs.into_iter().find(|a| !a.is_empty()).unwrap_or_default();
    talks.story = story(arc, portraits.iter().flat_map(|p| &p.dodges).chain(dodges));
    talks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogue::{Line, Outcome};

    fn p(of: &str, told: &str) -> Arc<Portrait> {
        Arc::new(
            Portrait::parse(&format!(
                "format_version: 1\nof: {of}\ntold: {told}\ndodges: [{{ about: [\"puits 7\"], say: \"{told} esquive.\" }}]\n\
                 backstage: {{ secrets: Il a saboté le puits. }}"
            ))
            .unwrap(),
        )
    }

    #[test]
    fn portraits_go_from_the_office_to_the_person_and_fit_who_they_are_of() {
        let all = [
            p("{ person: lars ahmadi }", "Personne"),
            p("{ title: Greffier }", "Fonction"),
            p("{ title: Greffier, at: M0001 }", "Lieu"),
            p("{ title: Greffier, at: M0002 }", "Ailleurs"),
        ];
        let post = Post { title: "Greffier".into(), at: "M0001".into(), heads: None };
        let his = of(all.iter(), Some(&post), "Lars Ahmadi");
        let mut cfg = LlmConfig { persona: Some("Tu es Lars.".into()), ..Default::default() };
        tell(&mut cfg, &his);
        assert_eq!(cfg.persona.as_deref(), Some("Tu es Lars. Fonction Lieu Personne"));
        assert!(!format!("{cfg:?}").contains("saboté"), "the backstage goes nowhere");
        assert!(of(all.iter(), None, "Zoé").is_empty());
        // The most precise dodge answers, with no model.
        let mut talks = talks(&his, vec![], (&[], &[]), |_| None);
        let now = std::time::Instant::now();
        let said = talks.heard("a", "Parle-moi du puits 7 !", now, &Default::default());
        assert!(matches!(&said, Outcome::Reply { line: Line::Exact(s), ended: true, .. } if s == "Personne esquive."));
        assert!(
            matches!(talks.heard("a", "le puits 7 ?", now, &Default::default()), Outcome::Reply { .. }),
            "each time"
        );
    }

    /// The dodge holds until the player earned the secret; then it is theirs, and the model is told so for them only.
    #[test]
    fn a_secret_is_told_to_who_earned_it() {
        let yaml = |reveal: &str| {
            format!(
                "format_version: 1\nof: {{ title: Second }}\ndodges: [{{ about: [puits 7], say: Connais pas., reveal: {reveal} }}]\n\
                 arc: [{{ title: Se méfie }}, {{ title: S'ouvre, when: [knows.puits_7], told: tu lui dois un service }}]"
            )
        };
        let good = "{ id: puits_7, when: [trust >= 40], say: C'était moi. }";
        let his = [Arc::new(Portrait::parse(&yaml(good)).unwrap())];
        let mut t = talks(&his, vec![], (&[], &[]), |_| None);
        let now = std::time::Instant::now();
        let mut say = |who: &str, trust: f64| {
            t.story.as_if(who, &[("trust".to_string(), trust)].into());
            match t.heard(who, "Le puits 7 ?", now, &Default::default()) {
                Outcome::Reply { line: Line::Exact(s), .. } => (s, t.story.told(who)),
                o => panic!("{o:?}"),
            }
        };
        assert_eq!(say("bob", 10.0), ("Connais pas.".to_string(), String::new()));
        let (said, told) = say("alice", 50.0);
        assert!(said == "C'était moi." && told.contains("C'était moi."), "{told}");
        assert!(say("alice", 50.0).1.contains("tu lui dois un service"), "and their story goes on");
        assert!(say("bob", 10.0).1.is_empty());
        for bad in [
            "{ id: puits_7, when: [], say: C'était moi. }",
            "{ id: 'puits 7', when: [trust >= 40], say: C'était moi. }",
            "{ id: puits_7, when: [confiance >= 40], say: C'était moi. }",
            "{ id: puits_7, when: [trust >= 40], say: '' }",
        ] {
            assert!(Portrait::parse(&yaml(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_portrait_of_nobody_or_an_empty_dodge_is_refused() {
        assert!(Portrait::parse("format_version: 1\nof: { at: M0001 }").is_err());
        assert!(
            Portrait::parse("format_version: 1\nof: { title: Second }\ndodges: [{ about: [], say: Non. }]").is_err()
        );
        assert!(
            Portrait::parse("format_version: 1\nof: { title: Second }\ndodges: [{ about: [x], say: ' ' }]").is_err()
        );
    }
}
