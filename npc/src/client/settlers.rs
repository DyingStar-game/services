//! The citizens talked to so often that they become NPCs for good. A citizen of a village's background crowd is nobody
//! until a parleur lends them its body (`client::citizen`); one the players come back to gets an NPC of their own, who
//! keeps their name, their face and what they remember, and lives in the village instead of waiting to be spoken to.
//!
//! The client decides who and plays them; the game server puts the NPC in the citizen's place (`crowd_settle`,
//! `CrowdBorrowServer.settle`), out of the players' sight. One nobody has spoken to for as long as the measures are kept
//! is of the crowd again. Notes and counts are the citizen's (`citizen::citizen_id`), whichever body they were told to.

use std::collections::{HashMap, HashSet};

use tracing::{info, warn};
use uuid::Uuid;

use super::{
    citizen::{self, Lent},
    definition::Definition,
    manage::{self, Manager},
    store::Store,
};
use crate::error::Result;

/// What an NPC is kept under in the store while it is a citizen for good: `citizen:<id>`.
pub const KEY_PREFIX: &str = "citizen:";
/// Lines answered to players before a citizen is somebody: two or three talks.
pub const REGULAR_TURNS: i64 = 10;

fn key_of(citizen: Uuid) -> String {
    format!("{KEY_PREFIX}{citizen}")
}

/// What a round has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Declare(Uuid),
    Release { citizen: Uuid, npc: Uuid },
}

/// Pure: `regulars`, the most spoken to first; `links`: citizen -> NPC. The settled stay for as long as somebody has
/// spoken to them (`known`); the free places go to the most spoken to.
pub fn plan(regulars: &[Uuid], known: &HashSet<Uuid>, links: &HashMap<Uuid, Uuid>, max: usize) -> Vec<Step> {
    let mut steps: Vec<Step> =
        links.iter().filter(|(c, _)| !known.contains(c)).map(|(c, n)| Step::Release { citizen: *c, npc: *n }).collect();
    let free = max.saturating_sub(links.len() - steps.len());
    steps.extend(regulars.iter().filter(|c| !links.contains_key(c)).take(free).map(|c| Step::Declare(*c)));
    steps
}

/// What the citizen is played on: their persona, and a quiet life around where the game puts them.
pub fn definition_of(lent: &Lent, npc: Uuid) -> Result<Definition> {
    let who = citizen::citizen(lent);
    let yaml = format!(
        "format_version: 1\nnpc: \"{npc}\"\nname: \"{}\"\naction_profile: [llm_turn, detect_player_and_greet, take_a_walk]\n\
         llm: {{ tools: [say, remember, no_op] }}\ntake_a_walk: {{ radius_m: 12, pause_s: 40, max_distance_m: 30 }}\n",
        who.name
    );
    let mut d = Definition::parse_as(&yaml, &key_of(citizen::citizen_id(lent)))?;
    if let Some(llm) = d.llm.as_mut() {
        llm.persona = Some(who.persona);
        llm.remembers_as = Some(citizen::citizen_id(lent));
    }
    d.citizen = Some(lent.clone());
    Ok(d)
}

/// The NPCs this client keeps for citizens: citizen -> NPC.
async fn links(store: &Store) -> Result<HashMap<Uuid, Uuid>> {
    let declared = store.declared().await?.into_iter();
    Ok(declared.filter_map(|(npc, key)| Some((key.strip_prefix(KEY_PREFIX)?.parse().ok()?, npc))).collect())
}

/// One round, before the roster is taken: declares and releases through `m`. Returns the definitions to play.
pub async fn round(m: &mut Manager, store: &Store, max: u32) -> Vec<Definition> {
    match settle(m, store, max as usize).await {
        Ok(d) => d,
        Err(e) => {
            warn!(error = %e, "cannot tell which citizens are NPCs for good");
            Vec::new()
        }
    }
}

async fn settle(m: &mut Manager, store: &Store, max: usize) -> Result<Vec<Definition>> {
    let met = store.citizens().await?;
    let lent_of: HashMap<Uuid, &Lent> = met.iter().map(|(l, _)| (citizen::citizen_id(l), l)).collect();
    let known: HashSet<Uuid> = lent_of.keys().copied().collect();
    let regulars: Vec<Uuid> =
        met.iter().filter(|(_, turns)| *turns >= REGULAR_TURNS).map(|(l, _)| citizen::citizen_id(l)).collect();
    for step in plan(&regulars, &known, &links(store).await?, max) {
        match step {
            Step::Declare(id) => {
                if m.npcs.len() >= m.max as usize {
                    break;
                }
                let name = citizen::citizen_name(lent_of[&id]);
                let (first_name, last_name) = manage::split_name(&name);
                let named = crate::npc::provision::Declaration { first_name, last_name, planet: None };
                // Another in the game may have that name: the players read the citizen's all the same.
                let declared = match m.declare(named).await {
                    Ok(n) => Ok(n),
                    Err(_) => m.declare(Default::default()).await,
                };
                match declared {
                    Ok(npc) => {
                        store.declare(npc.id, &key_of(id)).await?;
                        info!(citizen = %name, id = %npc.id, "a citizen spoken to often: an NPC for good");
                        m.npcs.push(npc);
                    }
                    Err(e) => warn!(citizen = %name, error = %e, "no NPC for a citizen; tried again at the next round"),
                }
            }
            Step::Release { citizen, npc } => {
                if m.npcs.iter().any(|n| n.id == npc) {
                    m.release(npc).await?;
                    m.npcs.retain(|n| n.id != npc);
                }
                store.drop_npc(npc).await?;
                info!(%citizen, id = %npc, "nobody speaks to this citizen any more: of the crowd again");
            }
        }
    }
    let links = links(store).await?;
    Ok(met
        .iter()
        .filter_map(|(l, _)| {
            definition_of(l, *links.get(&citizen::citizen_id(l))?)
                .map_err(|e| warn!(error = %e, "no definition for a citizen"))
                .ok()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn the_most_spoken_to_settle_within_the_places() {
        let regulars = [id(1), id(2), id(3)];
        let known = HashSet::from([id(1), id(2), id(3), id(9)]);
        assert_eq!(plan(&regulars, &known, &HashMap::new(), 2), vec![Step::Declare(id(1)), Step::Declare(id(2))]);
        let links = HashMap::from([(id(9), id(100))]);
        assert_eq!(plan(&regulars, &known, &links, 2), vec![Step::Declare(id(1))], "the settled keep their place");
        assert!(plan(&regulars, &known, &links, 0).is_empty(), "none more, none thrown out");
    }

    #[test]
    fn one_nobody_speaks_to_any_more_leaves_their_place() {
        let links = HashMap::from([(id(9), id(100))]);
        let steps = plan(&[id(1)], &HashSet::from([id(1)]), &links, 1);
        assert_eq!(steps, vec![Step::Release { citizen: id(9), npc: id(100) }, Step::Declare(id(1))]);
    }

    #[test]
    fn the_npc_is_the_citizen() {
        let lent = Lent { citizen: 17, village: "v".into(), seed: 4242, female: true, workplace: None };
        let d = definition_of(&lent, id(100)).unwrap();
        assert_eq!(d.name, "Sofia Moreno");
        assert_eq!(d.citizen.as_ref(), Some(&lent));
        assert!(d.action_profile.iter().any(|a| a == "take_a_walk"), "a life, not only talk");
        let llm = d.llm.unwrap();
        assert!(llm.persona.unwrap().contains("Sofia Moreno"));
        assert_eq!(llm.remembers_as, Some(citizen::citizen_id(&lent)), "what they were told before is theirs");
    }
}
