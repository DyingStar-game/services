//! Between the NPC's model and its mind (`docs/NPC_CERVEAU.md` §6): the model
//! sees what the mind feels and does, and may commit the NPC to one of the
//! mind's goals for whoever it talks to. The mind keeps the last word: a promise
//! is one more input (`want.<goal>`), weighed against hunger, tiredness and the
//! shift, honoured when they allow, dropped once kept or expired.
//!
//! Both sides meet in the NPC's state (its blackboard), within one client.

use serde::{Deserialize, Serialize};

use crate::{clock::unix_s, horizon::messages::Vec3, npc::state::NpcState};

/// The mind's summary for the model, written by the brain at every weighing.
pub const SUMMARY_KEY: &str = "mind:summary";
/// Its inputs (needs, shift, promises…), for dialogue conditions.
pub const INPUTS_KEY: &str = "mind:inputs";
const PROMISE_PREFIX: &str = "want:";
/// How strongly a promise pulls (0..1); needs that press harder win.
pub const STRENGTH: f64 = 0.8;
/// A promise not kept within this is let go (real seconds).
pub const LIFETIME_S: u64 = 3600;
/// A meeting with a date is kept this long after it: a client that was off at the time still honours it.
pub const MEETING_GRACE_S: u64 = 6 * 3600;
/// The longest delay of a meeting, in minutes: thirty days.
pub const MAX_DELAY_MIN: u32 = 30 * 1440;
/// The place and the person a promise names, for its goal's steps.
pub const PROMISED: &str = "promised";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// The goal under way, and what it is.
    pub goal: Option<String>,
    pub doing: Option<String>,
    /// What it feels (`tu as faim`).
    pub feel: Vec<String>,
    /// How its personality shows (`bavard`, `réservé`).
    #[serde(default)]
    pub personality: Vec<String>,
    /// The activity of its shift now (`work`, `meal`…).
    pub shift: Option<String>,
    /// The goals it may be committed to.
    pub offers: Vec<Offer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub goal: String,
    pub about: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromisedPlace {
    pub id: String,
    pub frame: String,
    pub position: Vec3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Promise {
    pub goal: String,
    /// Whom it was made to (their uuid) and their name.
    pub to: String,
    pub to_name: Option<String>,
    pub place: Option<PromisedPlace>,
    pub strength: f64,
    /// Unix seconds (UTC).
    pub until: u64,
    /// Unix seconds (UTC): the promise pulls only from then on (a meeting « in ten minutes »); 0 = now.
    #[serde(default)]
    pub not_before: u64,
}

impl Promise {
    /// Whether the promise already pulls.
    pub fn due(&self) -> bool {
        self.not_before <= unix_s()
    }
}

/// « dans 10 minutes », « dans 3 heures », « dans 2 jours » for a delay in seconds.
pub fn delay_label(secs: u64) -> String {
    match secs {
        0..=89 => "dans un instant".into(),
        90..=5399 => format!("dans {} minutes", (secs + 30) / 60),
        5400..=129_599 => format!("dans {} heures", (secs + 1800) / 3600),
        _ => format!("dans {} jours", (secs + 43_200) / 86_400),
    }
}

pub fn summary(state: &NpcState) -> Option<Summary> {
    serde_json::from_value(state.get(SUMMARY_KEY)?).ok()
}

pub fn set_summary(state: &NpcState, s: &Summary) {
    if let Ok(v) = serde_json::to_value(s) {
        state.set(SUMMARY_KEY, v);
    }
}

/// Make a promise (a new one on the same goal replaces it).
pub fn give(state: &NpcState, mut p: Promise) {
    p.until = if p.not_before > unix_s() { p.not_before + MEETING_GRACE_S } else { unix_s() + LIFETIME_S };
    p.strength = p.strength.clamp(0.0, 1.0);
    if let Ok(v) = serde_json::to_value(&p) {
        state.set(format!("{PROMISE_PREFIX}{}", p.goal), v);
    }
}

/// Promises kept from before, with their own deadlines (expired ones dropped).
pub fn restore(state: &NpcState, kept: &[Promise]) {
    let now = unix_s();
    for p in kept.iter().filter(|p| p.until > now) {
        if let Ok(v) = serde_json::to_value(p) {
            state.set(format!("{PROMISE_PREFIX}{}", p.goal), v);
        }
    }
}

/// The model takes its word back.
pub fn renounce(state: &NpcState, goal: &str) -> Option<Promise> {
    keep(state, goal)
}

/// The promises still to keep; the expired ones are let go.
pub fn pending(state: &NpcState) -> Vec<Promise> {
    let now = unix_s();
    let mut out = Vec::new();
    for (k, v) in state.snapshot().board {
        if !k.starts_with(PROMISE_PREFIX) {
            continue;
        }
        match serde_json::from_value::<Promise>(v) {
            Ok(p) if p.until > now => out.push(p),
            _ => {
                state.remove(&k);
            }
        }
    }
    out.sort_by(|a, b| a.goal.cmp(&b.goal));
    out
}

pub fn of(state: &NpcState, goal: &str) -> Option<Promise> {
    pending(state).into_iter().find(|p| p.goal == goal)
}

/// Kept: it pulls no more.
pub fn keep(state: &NpcState, goal: &str) -> Option<Promise> {
    let p = of(state, goal)?;
    state.remove(&format!("{PROMISE_PREFIX}{goal}"));
    Some(p)
}

/// The promise behind the goal under way.
pub fn current(state: &NpcState) -> Option<Promise> {
    of(state, &summary(state)?.goal?)
}

/// What the model is told of the mind: feelings, what it does, its shift, its
/// promises, and what it may promise.
pub fn render(state: &NpcState) -> Option<String> {
    let s = summary(state)?;
    let mut out = String::new();
    if !s.personality.is_empty() {
        out.push_str(&format!("\nTon caractère : {}.", s.personality.join(", ")));
    }
    if !s.feel.is_empty() {
        out.push_str(&format!("\nCe que tu ressens : {}.", s.feel.join(", ")));
    }
    if let Some(d) = s.doing.or(s.goal) {
        out.push_str(&format!("\nCe que tu es en train de faire : {d}."));
    }
    if let Some(sh) = s.shift {
        let what = match sh.as_str() {
            "work" => "tu es à ton service",
            "off" => "tu n'es pas de service",
            _ => "",
        };
        if !what.is_empty() {
            out.push_str(&format!("\nTon emploi du temps : {what}."));
        }
    }
    let promises = pending(state);
    let about = |g: &str| s.offers.iter().find(|o| o.goal == g).map_or(g.to_string(), |o| o.about.clone());
    if !promises.is_empty() {
        out.push_str("\nTes promesses en cours :");
        for p in &promises {
            let to = p.to_name.as_deref().unwrap_or("quelqu'un");
            let at = p.place.as_ref().map(|x| format!(" ({})", x.id)).unwrap_or_default();
            let when = if p.due() {
                String::new()
            } else {
                format!(", {}", delay_label(p.not_before.saturating_sub(unix_s())))
            };
            out.push_str(&format!("\n- à {to} : {}{at}{when}", about(&p.goal)));
        }
    }
    if !s.offers.is_empty() {
        out.push_str("\nCe que tu peux promettre (outil `promise`, champ `goal`) :");
        for o in &s.offers {
            out.push_str(&format!("\n- {} : {}", o.goal, o.about));
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn promise(goal: &str) -> Promise {
        Promise {
            goal: goal.into(),
            to: "alice".into(),
            to_name: Some("Alice".into()),
            place: None,
            strength: 3.0,
            until: 0,
            not_before: 0,
        }
    }

    #[test]
    fn promises_are_given_found_kept_and_shown_to_the_model() {
        let st = NpcState::new();
        assert!(render(&st).is_none(), "no mind, nothing told");
        set_summary(
            &st,
            &Summary {
                goal: Some("aider".into()),
                doing: None,
                feel: vec!["tu as faim".into()],
                personality: vec!["bavard".into()],
                shift: Some("work".into()),
                offers: vec![Offer { goal: "aider".into(), about: "aider quelqu'un à porter".into() }],
            },
        );
        give(&st, promise("aider"));
        assert_eq!(pending(&st)[0].strength, 1.0, "bounded");
        assert_eq!(current(&st).unwrap().to, "alice");
        let told = render(&st).unwrap();
        for part in
            ["Ton caractère : bavard", "tu as faim", "à ton service", "à Alice : aider quelqu'un à porter", "- aider :"]
        {
            assert!(told.contains(part), "{part} in {told}");
        }
        assert!(keep(&st, "aider").is_some());
        assert!(pending(&st).is_empty() && keep(&st, "aider").is_none());
    }

    #[test]
    fn promises_come_back_with_their_deadline() {
        let st = NpcState::new();
        let mut p = promise("aider");
        p.until = unix_s() + 10;
        let mut old = promise("vieux");
        old.until = 1;
        restore(&st, &[p.clone(), old]);
        assert_eq!(pending(&st), [p], "the expired one is not brought back");
        assert!(renounce(&st, "aider").is_some() && pending(&st).is_empty());
    }

    #[test]
    fn an_expired_promise_is_let_go() {
        let st = NpcState::new();
        let mut p = promise("aider");
        p.until = 1;
        st.set("want:aider", serde_json::to_value(&p).unwrap());
        assert!(pending(&st).is_empty());
        assert!(st.get("want:aider").is_none());
    }

    #[test]
    fn a_meeting_in_the_future_pulls_only_when_it_is_due_and_is_shown_with_its_delay() {
        let st = NpcState::new();
        let mut p = promise("meet");
        p.not_before = unix_s() + 3 * 86_400;
        give(&st, p);
        let kept = of(&st, "meet").expect("kept");
        assert!(!kept.due(), "not yet");
        assert_eq!(
            kept.until,
            kept.not_before + MEETING_GRACE_S,
            "it lives six hours past its date: a client that was off still honours it"
        );
        let mut due = kept.clone();
        due.not_before = unix_s() - 1;
        assert!(due.due());
        assert_eq!(delay_label(600), "dans 10 minutes");
        assert_eq!(delay_label(3 * 3600), "dans 3 heures");
        assert_eq!(delay_label(3 * 86_400), "dans 3 jours");
        assert_eq!(delay_label(20), "dans un instant");
    }

    #[test]
    fn an_old_stored_promise_without_a_date_is_due_now() {
        let p: Promise =
            serde_json::from_str(r#"{"goal":"join","to":"a","to_name":null,"place":null,"strength":0.8,"until":99}"#)
                .unwrap();
        assert!(p.due());
    }
}
