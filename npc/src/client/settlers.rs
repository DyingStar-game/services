//! The citizens talked to so often that they become NPCs for good. A citizen of a village's background crowd is nobody
//! until a parleur lends them its body (`client::citizen`); one the players come back to gets an NPC of their own, who
//! keeps their name, their face and what they remember, and lives in the village instead of waiting to be spoken to.
//!
//! The client decides who and plays them; the game server puts the NPC in the citizen's place (`crowd_settle`,
//! `CrowdBorrowServer.settle`), out of the players' sight. Their number is bounded: one nobody speaks to any more is of
//! the crowd again, sooner when another waits for the place ([`plan`]). Who heads a company settles at the first talk. Notes and counts are the citizen's (`citizen::citizen_id`), whichever body they were told to.

use std::collections::{HashMap, HashSet};

use tracing::{info, warn};
use uuid::Uuid;

use super::{
    citizen::{self, Lent, Phase},
    definition::{Definition, Spot},
    manage::{self, Manager},
    store::Store,
    ties,
};
use crate::{error::Result, npc::spec::PlaceWhereWork};

/// What an NPC is kept under in the store while it is a citizen for good: `citizen:<id>`.
pub const KEY_PREFIX: &str = "citizen:";
/// Lines answered to players before a citizen is somebody: two or three talks.
pub const REGULAR_TURNS: i64 = 10;

/// Players who spoke to a citizen, and days they did, before the citizen is somebody in the village's story: a
/// character, who may take up a trade of their own.
pub const CHARACTER_PLAYERS: i64 = 3;
pub const CHARACTER_DAYS: i64 = 3;
/// Characters in one village at most: a village has one or two people everybody knows.
pub const CHARACTERS_A_VILLAGE: usize = 2;

/// A settled citizen this long without a word yields their place to one who waits for it.
pub const YIELDS_AFTER_S: i64 = 24 * 3600;
/// This long without a word, they are of the crowd again even if nobody waits.
pub const LEAVES_AFTER_S: i64 = 7 * 24 * 3600;

fn key_of(citizen: Uuid) -> String {
    format!("{KEY_PREFIX}{citizen}")
}

/// What a round has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Declare(Uuid),
    Release { citizen: Uuid, npc: Uuid },
}

/// A citizen spoken to: how many lines they answered, and when the last one was (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Met {
    pub id: Uuid,
    pub turns: i64,
    pub last: i64,
    /// Heads a company: somebody from the first word.
    pub head: bool,
}

/// Pure: who becomes an NPC and who is of the crowd again. `met`: the most spoken to first; `links`: citizen -> NPC;
/// `watched`: the NPCs a player has before them, who never vanish.
///
/// There are never more than `max`. Nobody is lost to it: whoever leaves is drawn by the crowd again, with their name,
/// their face and what they remember, and is an NPC again once they are spoken to.
pub fn plan(met: &[Met], links: &HashMap<Uuid, Uuid>, watched: &HashSet<Uuid>, max: usize, now: i64) -> Vec<Step> {
    let last_of = |c: &Uuid| met.iter().find(|m| m.id == *c).map_or(0, |m| m.last);
    let mut waiting: Vec<&Met> = met
        .iter()
        .filter(|m| (m.head || m.turns >= REGULAR_TURNS) && now - m.last < LEAVES_AFTER_S && !links.contains_key(&m.id))
        .collect();
    waiting.sort_by_key(|m| !m.head);
    // The longest silent first.
    let mut settled: Vec<(i64, Uuid, Uuid)> = links.iter().map(|(c, n)| (last_of(c), *c, *n)).collect();
    settled.sort();
    let mut kept = settled.len();
    let mut steps = Vec::new();
    for (last, citizen, npc) in settled {
        let silent = now - last;
        let wanted =
            kept > max || (kept + 1 > max && silent >= YIELDS_AFTER_S && waiting.len() > max.saturating_sub(kept));
        if !watched.contains(&npc) && (silent >= LEAVES_AFTER_S || wanted) {
            steps.push(Step::Release { citizen, npc });
            kept -= 1;
        }
    }
    waiting.truncate(max.saturating_sub(kept));
    steps.extend(waiting.iter().map(|m| Step::Declare(m.id)));
    steps
}

/// Pure: the characters among the settled citizens. `prominent`: who counts for the players, the most first.
pub fn characters(prominent: &[Uuid], village_of: &HashMap<Uuid, String>, settled: &HashSet<Uuid>) -> HashSet<Uuid> {
    let mut in_village: HashMap<&str, usize> = HashMap::new();
    let mut out = HashSet::new();
    for id in prominent.iter().filter(|id| settled.contains(id)) {
        let Some(village) = village_of.get(id) else { continue };
        let n = in_village.entry(village).or_default();
        if *n < CHARACTERS_A_VILLAGE {
            *n += 1;
            out.insert(*id);
        }
    }
    out
}

/// What they do at that time of their day; talking comes with all of it.
pub fn actions_of(phase: Phase) -> &'static [&'static str] {
    match phase {
        Phase::Work => &["llm_turn", "dialogue", "detect_player_and_greet", "going_to_work"],
        Phase::Evening => &["llm_turn", "dialogue", "detect_player_and_greet", "take_a_walk"],
        Phase::Night => &["llm_turn", "dialogue", "go_home"],
    }
}

/// What the citizen is played on: their persona, and a quiet life around where the game puts them. A `character` of the
/// village has a standing, too.
pub fn definition_of(lent: &Lent, npc: Uuid, character: bool) -> Result<Definition> {
    let who = citizen::citizen(lent);
    let yaml = format!(
        "format_version: 1\nnpc: \"{npc}\"\nname: \"{}\"\naction_profile: [llm_turn, detect_player_and_greet, take_a_walk]\n\
         llm: {{ tools: [say, remember, no_op] }}\ntake_a_walk: {{ radius_m: 12, pause_s: 40, max_distance_m: 30 }}\n",
        who.name
    );
    let mut d = Definition::parse_as(&yaml, &key_of(citizen::citizen_id(lent)))?;
    if let Some(llm) = d.llm.as_mut() {
        llm.persona = Some(who.persona + &if character { citizen::standing_of(lent) } else { String::new() });
        llm.knowledge = citizen::knowledge_of(lent);
        llm.remembers_as = Some(citizen::citizen_id(lent));
        llm.close = ties::close_to(lent);
    }
    if let Some(day) = &lent.day {
        let at = |position| Some(Spot::Fixed(PlaceWhereWork { uuid: lent.village.clone(), planet: None, position }));
        (d.home, d.work_place) = (at(day.home), at(day.work));
        d.action_profile.extend(["going_to_work", "go_home"].map(String::from));
    }
    d.action_profile.push("follow_player".into());
    d.post = lent.head.as_ref().map(citizen::Head::post);
    d.citizen = Some(lent.clone());
    d.character = character;
    Ok(d)
}

/// An office of a village: its political entity in `social`, and the title.
pub type Office = (Uuid, String);

/// What a round leaves for the services to know.
#[derive(Debug, Default)]
pub struct Told {
    /// The heads of companies who are NPCs now: company -> NPC; and those let go.
    pub heads: HashMap<Uuid, Uuid>,
    pub heads_gone: Vec<(Uuid, Uuid)>,
    /// The same for the offices of the villages: (political entity, title) -> NPC.
    pub officers: HashMap<Office, Uuid>,
    pub officers_gone: Vec<(Office, Uuid)>,
    /// The citizens spoken to, the last one spoken to at the end.
    pub met: Vec<Lent>,
    /// Who the transfers spare: village -> the citizens somebody would miss, the most spoken to first.
    pub kept: HashMap<Uuid, Vec<i64>>,
}

/// As many as universesimulator takes for a village.
const KEPT_A_VILLAGE: usize = 200;

/// Pure: whom the transfers spare: regulars and those who are NPCs. `met`: the most spoken to first.
fn kept(met: &[(Lent, i64, i64)], links: &HashMap<Uuid, Uuid>) -> HashMap<Uuid, Vec<i64>> {
    let mut out: HashMap<Uuid, Vec<i64>> = HashMap::new();
    for (lent, turns, _) in met {
        let Ok(village) = lent.village.parse() else { continue };
        if *turns >= REGULAR_TURNS || links.contains_key(&citizen::citizen_id(lent)) {
            let who = out.entry(village).or_default();
            if who.len() < KEPT_A_VILLAGE {
                who.push(lent.citizen);
            }
        }
    }
    out
}

/// The NPCs this client keeps for citizens: citizen -> NPC.
async fn links(store: &Store) -> Result<HashMap<Uuid, Uuid>> {
    let declared = store.declared().await?.into_iter();
    Ok(declared.filter_map(|(npc, key)| Some((key.strip_prefix(KEY_PREFIX)?.parse().ok()?, npc))).collect())
}

/// One round, before the roster is taken: declares and releases through `m`. Returns the definitions to play, and what to
/// tell the services (`None`: it could not be known). `watched`: the NPCs a player has before them.
pub async fn round(
    m: &mut Manager,
    store: &Store,
    watched: &HashSet<Uuid>,
    max: u32,
) -> (Vec<Definition>, Option<Told>) {
    match settle(m, store, watched, max as usize).await {
        Ok((d, told)) => (d, Some(told)),
        Err(e) => {
            warn!(error = %e, "cannot tell which citizens are NPCs for good");
            (Vec::new(), None)
        }
    }
}

async fn settle(
    m: &mut Manager,
    store: &Store,
    watched: &HashSet<Uuid>,
    max: usize,
) -> Result<(Vec<Definition>, Told)> {
    let mut told = Told::default();
    let met = store.citizens().await?;
    let lent_of: HashMap<Uuid, &Lent> = met.iter().map(|(l, ..)| (citizen::citizen_id(l), l)).collect();
    let spoken: Vec<Met> = met
        .iter()
        .map(|(l, turns, last)| Met { id: citizen::citizen_id(l), turns: *turns, last: *last, head: l.head.is_some() })
        .collect();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    for step in plan(&spoken, &links(store).await?, watched, max, now) {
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
                if let Some(head) = lent_of.get(&citizen).and_then(|l| l.head.as_ref()) {
                    if head.officer {
                        told.officers_gone.push(((head.company, head.title.clone()), npc));
                    } else {
                        told.heads_gone.push((head.company, npc));
                    }
                }
                info!(%citizen, id = %npc, "nobody speaks to this citizen any more: of the crowd again");
            }
        }
    }
    let links = links(store).await?;
    let village_of = lent_of.iter().map(|(id, l)| (*id, l.village.clone())).collect();
    let prominent = store.prominent(CHARACTER_PLAYERS, CHARACTER_DAYS).await?;
    let characters = characters(&prominent, &village_of, &links.keys().copied().collect());
    told.kept = kept(&met, &links);
    let mut by_time: Vec<&(Lent, i64, i64)> = met.iter().collect();
    by_time.sort_by_key(|(.., last)| *last);
    told.met = by_time.into_iter().map(|(l, ..)| l.clone()).collect();
    for (l, ..) in &met {
        if let (Some(h), Some(npc)) = (&l.head, links.get(&citizen::citizen_id(l))) {
            if h.officer {
                told.officers.insert((h.company, h.title.clone()), *npc);
            } else {
                told.heads.insert(h.company, *npc);
            }
        }
    }
    let played = met
        .iter()
        .filter_map(|(l, ..)| {
            let id = citizen::citizen_id(l);
            definition_of(l, *links.get(&id)?, characters.contains(&id))
                .map_err(|e| warn!(error = %e, "no definition for a citizen"))
                .ok()
        })
        .collect();
    Ok((played, told))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    const NOW: i64 = 1_000 * 86_400;

    /// Spoken to `hours` ago.
    fn met(n: u128, turns: i64, hours: i64) -> Met {
        Met { id: id(n), turns, last: NOW - hours * 3600, head: false }
    }

    fn settled(ids: &[u128]) -> HashMap<Uuid, Uuid> {
        ids.iter().map(|n| (id(*n), id(n + 100))).collect()
    }

    fn release(n: u128) -> Step {
        Step::Release { citizen: id(n), npc: id(n + 100) }
    }

    #[test]
    fn the_most_spoken_to_settle_within_the_places() {
        let all = [met(1, 40, 1), met(2, 30, 1), met(3, 20, 1), met(4, 9, 0)];
        let nobody = HashSet::new();
        let first = plan(&all, &HashMap::new(), &nobody, 2, NOW);
        assert_eq!(first, vec![Step::Declare(id(1)), Step::Declare(id(2))]);
        assert_eq!(plan(&all, &HashMap::new(), &nobody, 9, NOW).len(), 3, "a few words are not enough");
        assert!(plan(&all, &settled(&[1, 2]), &nobody, 2, NOW).is_empty(), "spoken to lately: they keep their place");
    }

    #[test]
    fn who_heads_a_company_is_an_npc_from_the_first_word() {
        let all = [met(1, 40, 1), Met { head: true, ..met(2, 1, 0) }];
        assert_eq!(plan(&all, &HashMap::new(), &HashSet::new(), 1, NOW), vec![Step::Declare(id(2))]);
    }

    #[test]
    fn the_transfers_spare_regulars_and_those_who_settled() {
        let village = id(9);
        let of = |citizen| Lent::from_value(&serde_json::json!({ "c": citizen, "v": village, "s": 1 })).unwrap();
        let all = [(of(1), 40, NOW), (of(2), 3, NOW), (of(3), 2, NOW)];
        let links = HashMap::from([(citizen::citizen_id(&of(3)), id(100))]);
        assert_eq!(kept(&all, &links), HashMap::from([(village, vec![1, 3])]));
    }

    #[test]
    fn a_village_has_a_few_characters_among_those_who_settled() {
        let village_of = HashMap::from([1, 2, 3, 4, 5].map(|n| (id(n), if n == 5 { "w" } else { "v" }.to_string())));
        let settled = HashSet::from([2, 3, 4, 5].map(id));
        let who = characters(&[1, 2, 3, 4, 5].map(id), &village_of, &settled);
        assert_eq!(who, HashSet::from([2, 3, 5].map(id)), "1 is of the crowd, 4 one too many in the village");
    }

    #[test]
    fn the_longest_silent_yields_to_one_who_waits() {
        let all = [met(1, 40, 30), met(2, 30, 50), met(3, 20, 1)];
        let nobody = HashSet::new();
        assert_eq!(plan(&all, &settled(&[1, 2]), &nobody, 2, NOW), vec![release(2), Step::Declare(id(3))]);
        assert!(plan(&all[..2], &settled(&[1, 2]), &nobody, 2, NOW).is_empty(), "nobody waits: nobody leaves");
        assert_eq!(plan(&all, &settled(&[1, 2]), &nobody, 3, NOW), vec![Step::Declare(id(3))], "a place is free");
    }

    #[test]
    fn nobody_leaves_before_a_players_eyes() {
        let all = [met(1, 40, 24 * 30), met(3, 20, 1)];
        assert!(plan(&all, &settled(&[1]), &HashSet::from([id(101)]), 1, NOW).is_empty(), "and none comes in excess");
        assert_eq!(plan(&all, &settled(&[1]), &HashSet::new(), 1, NOW), vec![release(1), Step::Declare(id(3))]);
    }

    #[test]
    fn those_nobody_speaks_to_any_more_leave_and_do_not_come_back_by_themselves() {
        let all = [met(1, 40, 24 * 8)];
        assert_eq!(plan(&all, &settled(&[1, 2]), &HashSet::new(), 4, NOW).len(), 2, "2: no measure left of them");
        assert!(plan(&all, &HashMap::new(), &HashSet::new(), 4, NOW).is_empty());
    }

    #[test]
    fn fewer_places_send_the_longest_silent_back() {
        let all = [met(1, 40, 2), met(2, 30, 1)];
        assert_eq!(plan(&all, &settled(&[1, 2]), &HashSet::new(), 1, NOW), vec![release(1)]);
    }

    #[test]
    fn the_npc_is_the_citizen() {
        let lent = Lent {
            citizen: 17,
            village: "v".into(),
            seed: 4242,
            female: true,
            workplace: None,
            status: None,
            day: None,
            head: None,
            notables: Vec::new(),
            ties: Vec::new(),
            around: Default::default(),
        };
        let d = definition_of(&lent, id(100), false).unwrap();
        assert_eq!(d.name, "Sofia Moreno");
        assert_eq!(d.citizen.as_ref(), Some(&lent));
        assert!(d.action_profile.iter().any(|a| a == "take_a_walk"), "a life, not only talk");
        assert!(d.work_place.is_none(), "a game that does not tell their day: they stroll");
        let place = |x| crate::horizon::messages::Vec3 { x, y: 0.0, z: 0.0 };
        let day = citizen::Day { home: place(1.0), work: place(9.0), wake: 6.0, end: 17.0, sleep: 22.0, lag: 0.0 };
        let worker = definition_of(&Lent { day: Some(day), ..lent.clone() }, id(100), true).unwrap();
        let persona = |d: &Definition| d.llm.as_ref().unwrap().persona.clone().unwrap();
        assert!(persona(&worker).contains("te connaissent") && !persona(&d).contains("te connaissent"));
        let spec = worker.to_spec("me", false).unwrap();
        assert_eq!(spec.place_where_work.map(|p| (p.uuid, p.position.x)), Some(("v".into(), 9.0)));
        for phase in [Phase::Work, Phase::Evening, Phase::Night] {
            // `dialogue` is always at hand (`ActionRegistry::from_spec`): no profile names it.
            let known = |a: &&str| *a == "dialogue" || worker.action_profile.iter().any(|p| p == a);
            assert!(actions_of(phase).iter().all(known), "{phase:?}");
        }
        let llm = d.llm.unwrap();
        assert!(llm.persona.unwrap().contains("Sofia Moreno"));
        assert_eq!(llm.remembers_as, Some(citizen::citizen_id(&lent)), "what they were told before is theirs");
    }
}
