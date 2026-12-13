//! How a person's line weighs on what an NPC feels for them ([`affinity`]), and what its village says of them
//! ([`rumor`]): the bookkeeping of a conversation, apart from the model's turn that calls it (`actions::llm_turn`).
//!
//! The first time, what the game says of the player (Social) makes a first impression; each line is one more
//! exchange; a kind word or an insult is felt and told to the village; what the others of the village say of the
//! player is heard, as hearsay that weighs little and is handed to the model as such, never as a fact.

use uuid::Uuid;

use super::{
    affinity, knowledge,
    rumor::{Kind, Rumors},
};
use crate::{gateway::skill::Desk, npc::state::NpcState};

/// The NPC among the characters of its village: who it is, the village's name, the talk they share.
pub struct Village<'a> {
    pub me: Uuid,
    pub name: &'a str,
    pub rumors: &'a Rumors,
}

impl Village<'_> {
    /// What the NPC saw `who` (named `name`) do, told to the others of the village.
    pub fn tell(&self, who: &str, name: &str, kind: Kind) {
        self.rumors.spread(self.me, self.name, who, name, kind);
    }
}

/// The tone of a line toward the NPC itself, as the interpreter read it (`llm::intent::Asks`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Tone {
    pub kind: bool,
    pub rude: bool,
}

/// A person (`who`, named `name`) said a line to the NPC. `desk`: the way to Social for a first impression (none: no
/// first impression yet); `village`: none outside a village (no gossip). Returns the hearsay to tell the model.
pub async fn on_line(
    state: &NpcState,
    desk: Option<&Desk>,
    who: &str,
    name: &str,
    tone: Tone,
    village: Option<&Village<'_>>,
) -> Vec<String> {
    if affinity::unprimed(state, who) {
        if let Some((reputation, standing)) = match desk {
            Some(desk) => knowledge::stranger(desk, who).await,
            None => None,
        } {
            affinity::prime(state, who, affinity::prior(reputation, standing));
        }
    }
    felt(state, who, name, tone, village)
}

/// What needs no service: the exchange counted, the tone felt and told, the village's hearsay heard.
fn felt(state: &NpcState, who: &str, name: &str, tone: Tone, village: Option<&Village<'_>>) -> Vec<String> {
    affinity::talked(state, who);
    for (said, delta, kind) in [(tone.kind, affinity::KIND, Kind::Kind), (tone.rude, affinity::RUDE, Kind::Rude)] {
        if said {
            affinity::add(state, who, delta);
            if let Some(v) = village {
                v.tell(who, name, kind);
            }
        }
    }
    let Some(v) = village else { return Vec::new() };
    v.rumors
        .hear(v.me, v.name, who)
        .into_iter()
        .map(|h| {
            affinity::add(state, who, h.kind.weight());
            format!(
                "Ouï-dire : {} (une rumeur, pas un fait : ne l'affirme pas).",
                h.kind.line(&crate::llm::validate::sanitize_text(&h.name))
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_kind_word_is_felt_and_told_an_insult_costs_more_and_nothing_is_told_outside_a_village() {
        let (st, rumors) = (NpcState::new(), Rumors::default());
        let village = Village { me: Uuid::new_v4(), name: "Halcyon", rumors: &rumors };
        let heard = on_line(&st, None, "alice", "Alice", Tone { kind: true, rude: false }, Some(&village)).await;
        assert!(heard.is_empty(), "nobody else spoke of her yet");
        assert_eq!(affinity::of(&st, "alice"), affinity::TALK + affinity::KIND);
        assert_eq!(affinity::talks(&st, "alice"), 1);
        assert_eq!(rumors.len(), 1, "the village is told");
        on_line(&st, None, "bob", "Bob", Tone { kind: false, rude: true }, None).await;
        assert!(affinity::of(&st, "bob") < 0);
        assert_eq!(rumors.len(), 1, "outside a village, nobody is told");
    }
}
