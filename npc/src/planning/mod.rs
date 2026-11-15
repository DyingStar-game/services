//! Planification d'objectifs (prototype) : le LLM choisit un **but**, ce module
//! trouve les **compétences** à enchaîner pour l'atteindre.
//!
//! Aujourd'hui le modèle choisissait des outils de bas niveau (`enter_vehicle`,
//! puis `start_engine`, puis `drive_to`…) et devait connaître l'ordre. Un modèle de
//! 4 B s'y trompe. Ici, chaque compétence déclare ses préconditions et ses effets
//! sur des *faits* typés tirés du monde ; une recherche de plus court chemin
//! (GOAP léger) compose le plan. Le modèle n'a plus qu'à dire où il veut aller.
//!
//! Pur et sans effet de bord : les faits entrent, une liste de compétences sort.
//! L'exécution (et la vérification de chaque effet contre le monde réel) est dans
//! `actions::llm_turn`. Prototype sur la chaîne « véhicule » ; d'autres chaînes
//! (dépôt de marchandises…) s'y ajouteraient en déclarant leurs compétences.

use std::{cmp::Reverse, collections::{BinaryHeap, HashMap}};

/// Une proposition vraie ou fausse sur le monde du PNJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fact {
    /// Au moins un véhicule est en vue.
    VehicleVisible,
    /// Assez près du véhicule pour monter (à sa portière).
    NearVehicle,
    /// Assis dans un véhicule.
    Aboard,
    /// À la place du conducteur.
    Driver,
    /// Moteur allumé (du véhicule conduit).
    EngineOn,
    /// A conduit jusqu'à la destination demandée.
    AtDestination,
}

impl Fact {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Ensemble de faits vrais (un masque de bits : l'espace d'états est minuscule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Facts(u8);

impl Facts {
    pub fn of(facts: &[Fact]) -> Self {
        Self(facts.iter().fold(0, |m, f| m | f.bit()))
    }

    pub fn has(self, f: Fact) -> bool {
        self.0 & f.bit() != 0
    }

    pub fn with(self, f: Fact, on: bool) -> Self {
        Self(if on { self.0 | f.bit() } else { self.0 & !f.bit() })
    }

    fn all(self, fs: &[Fact]) -> bool {
        fs.iter().all(|f| self.has(*f))
    }

    fn none(self, fs: &[Fact]) -> bool {
        fs.iter().all(|f| !self.has(*f))
    }
}

/// Une capacité du PNJ, avec ce qu'elle exige et ce qu'elle change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Skill {
    /// Marcher jusqu'à la portière du véhicule en vue.
    Approach,
    /// Ouvrir, s'asseoir (place conducteur de préférence), refermer.
    Board,
    /// Ouvrir, s'asseoir en passager (côté opposé), refermer.
    BoardPassenger,
    StartEngine,
    StopEngine,
    /// Descendre du véhicule.
    Exit,
    /// Conduire jusqu'à la destination, se garer, descendre.
    DriveTo,
}

/// Préconditions, effets et coût d'une compétence.
pub struct SkillDef {
    pub requires: &'static [Fact],
    pub forbids: &'static [Fact],
    pub adds: &'static [Fact],
    pub removes: &'static [Fact],
    /// Plus le coût est bas, plus le plan est préféré à nombre d'étapes égal.
    pub cost: u32,
}

impl Skill {
    pub const ALL: [Skill; 7] = [
        Self::Approach,
        Self::Board,
        Self::BoardPassenger,
        Self::StartEngine,
        Self::StopEngine,
        Self::Exit,
        Self::DriveTo,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Approach => "approach",
            Self::Board => "board",
            Self::BoardPassenger => "board_passenger",
            Self::StartEngine => "start_engine",
            Self::StopEngine => "stop_engine",
            Self::Exit => "exit",
            Self::DriveTo => "drive_to",
        }
    }

    pub fn def(self) -> SkillDef {
        use Fact::*;
        match self {
            Self::Approach => SkillDef {
                requires: &[VehicleVisible],
                forbids: &[Aboard, NearVehicle],
                adds: &[NearVehicle],
                removes: &[],
                cost: 3,
            },
            Self::Board => SkillDef {
                requires: &[NearVehicle],
                forbids: &[Aboard],
                adds: &[Aboard, Driver],
                removes: &[NearVehicle],
                cost: 2,
            },
            // Même portée que `Board`, mais sans le volant : le plan qui veut conduire ne
            // l'utilise jamais (il lui faut `Driver`).
            Self::BoardPassenger => SkillDef {
                requires: &[NearVehicle],
                forbids: &[Aboard],
                adds: &[Aboard],
                removes: &[NearVehicle],
                cost: 2,
            },
            Self::StartEngine => SkillDef {
                requires: &[Driver],
                forbids: &[EngineOn],
                adds: &[EngineOn],
                removes: &[],
                cost: 1,
            },
            Self::StopEngine => SkillDef {
                requires: &[Driver, EngineOn],
                forbids: &[],
                adds: &[],
                removes: &[EngineOn],
                cost: 1,
            },
            Self::Exit => SkillDef {
                requires: &[Aboard],
                forbids: &[],
                adds: &[NearVehicle],
                removes: &[Aboard, Driver, EngineOn],
                cost: 1,
            },
            // Se garer et descendre font partie de la conduite (comme `drive_to_factory`).
            Self::DriveTo => SkillDef {
                requires: &[Driver, EngineOn],
                forbids: &[],
                adds: &[AtDestination],
                removes: &[Aboard, Driver, EngineOn, NearVehicle],
                cost: 10,
            },
        }
    }

    pub fn applicable(self, s: Facts) -> bool {
        let d = self.def();
        s.all(d.requires) && s.none(d.forbids)
    }

    /// Les faits après la compétence, si tout se passe comme prévu.
    pub fn apply(self, s: Facts) -> Facts {
        let d = self.def();
        let s = d.removes.iter().fold(s, |s, f| s.with(*f, false));
        d.adds.iter().fold(s, |s, f| s.with(*f, true))
    }
}

/// Ce que le PNJ veut obtenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// Être assis dans un véhicule (n'importe quelle place, le volant de préférence).
    Aboard,
    /// Être assis dans un véhicule **sans** conduire (place passager).
    Passenger,
    EngineOn,
    EngineOff,
    /// Ne plus être dans un véhicule.
    Out,
    /// Avoir conduit jusqu'à la destination choisie.
    Arrived,
}

impl Goal {
    pub fn satisfied(self, s: Facts) -> bool {
        match self {
            Self::Aboard => s.has(Fact::Aboard),
            Self::Passenger => s.has(Fact::Aboard) && !s.has(Fact::Driver),
            Self::EngineOn => s.has(Fact::EngineOn),
            Self::EngineOff => !s.has(Fact::EngineOn),
            Self::Out => !s.has(Fact::Aboard),
            Self::Arrived => s.has(Fact::AtDestination),
        }
    }
}

/// Le plan le moins coûteux de `start` à `goal` (vide si le but est déjà atteint),
/// ou `None` s'il n'existe pas (ex. aucun véhicule en vue). Recherche de plus court
/// chemin sur l'espace des faits (au plus 64 états).
pub fn plan(start: Facts, goal: Goal) -> Option<Vec<Skill>> {
    if goal.satisfied(start) {
        return Some(Vec::new());
    }
    let mut best: HashMap<Facts, u32> = HashMap::from([(start, 0)]);
    let mut came: HashMap<Facts, (Facts, Skill)> = HashMap::new();
    let mut open = BinaryHeap::from([(Reverse(0u32), start.0)]);
    while let Some((Reverse(cost), bits)) = open.pop() {
        let here = Facts(bits);
        if cost > best[&here] {
            continue;
        }
        if goal.satisfied(here) {
            let mut steps = Vec::new();
            let mut cur = here;
            while let Some((prev, skill)) = came.get(&cur) {
                steps.push(*skill);
                cur = *prev;
            }
            steps.reverse();
            return Some(steps);
        }
        for skill in Skill::ALL.into_iter().filter(|s| s.applicable(here)) {
            let next = skill.apply(here);
            let c = cost + skill.def().cost;
            if best.get(&next).is_none_or(|b| c < *b) {
                best.insert(next, c);
                came.insert(next, (here, skill));
                open.push((Reverse(c), next.0));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::Fact::*;
    use super::Skill::*;
    use super::*;

    fn p(facts: &[Fact], goal: Goal) -> Option<Vec<Skill>> {
        plan(Facts::of(facts), goal)
    }

    #[test]
    fn a_goal_already_met_needs_no_step() {
        assert_eq!(p(&[Aboard, Driver], Goal::Aboard), Some(vec![]));
        assert_eq!(p(&[], Goal::EngineOff), Some(vec![]), "moteur déjà éteint");
        assert_eq!(p(&[], Goal::Out), Some(vec![]));
    }

    #[test]
    fn getting_in_from_far_walks_up_first() {
        assert_eq!(p(&[VehicleVisible], Goal::Aboard), Some(vec![Approach, Board]));
        assert_eq!(p(&[VehicleVisible, NearVehicle], Goal::Aboard), Some(vec![Board]));
    }

    #[test]
    fn a_passenger_boards_without_the_wheel() {
        assert_eq!(p(&[VehicleVisible], Goal::Passenger), Some(vec![Approach, BoardPassenger]));
        assert_eq!(p(&[VehicleVisible, NearVehicle], Goal::Passenger), Some(vec![BoardPassenger]));
        assert_eq!(p(&[Aboard], Goal::Passenger), Some(vec![]), "déjà passager");
        // Au volant, devenir passager veut dire descendre puis remonter de l'autre côté.
        assert_eq!(
            p(&[VehicleVisible, Aboard, Driver], Goal::Passenger),
            Some(vec![Exit, BoardPassenger])
        );
        // Un passager ne peut ni démarrer ni conduire sans changer de place.
        assert!(plan(Facts::of(&[VehicleVisible, Aboard]), Goal::EngineOn).unwrap().contains(&Exit));
    }

    #[test]
    fn starting_the_engine_chains_everything_it_needs() {
        assert_eq!(p(&[VehicleVisible], Goal::EngineOn), Some(vec![Approach, Board, StartEngine]));
        assert_eq!(p(&[Aboard, Driver], Goal::EngineOn), Some(vec![StartEngine]));
    }

    #[test]
    fn one_goal_replaces_the_hand_written_chain_to_the_factory() {
        // « Emmène-moi à l'usine » depuis la rue : approcher, monter, démarrer, conduire.
        assert_eq!(
            p(&[VehicleVisible], Goal::Arrived),
            Some(vec![Approach, Board, StartEngine, DriveTo])
        );
        // Déjà au volant moteur allumé : conduire seulement.
        assert_eq!(p(&[VehicleVisible, Aboard, Driver, EngineOn], Goal::Arrived), Some(vec![DriveTo]));
        // Au volant mais moteur éteint.
        assert_eq!(p(&[VehicleVisible, Aboard, Driver], Goal::Arrived), Some(vec![StartEngine, DriveTo]));
    }

    #[test]
    fn a_passenger_must_get_out_and_take_the_wheel() {
        let plan = p(&[VehicleVisible, Aboard], Goal::Arrived).unwrap();
        assert_eq!(plan, vec![Exit, Board, StartEngine, DriveTo], "assis passager : on descend et on reprend le volant");
    }

    #[test]
    fn no_vehicle_in_sight_means_no_plan() {
        assert_eq!(p(&[], Goal::Aboard), None);
        assert_eq!(p(&[], Goal::EngineOn), None);
        assert_eq!(p(&[], Goal::Arrived), None);
    }

    #[test]
    fn leaving_and_stopping_are_single_steps() {
        assert_eq!(p(&[Aboard, Driver, EngineOn], Goal::Out), Some(vec![Exit]));
        assert_eq!(p(&[Aboard, Driver, EngineOn], Goal::EngineOff), Some(vec![StopEngine]));
    }

    #[test]
    fn every_plan_really_reaches_its_goal_when_replayed() {
        // Propriété : pour tout état de départ et tout but, les étapes sont applicables
        // dans l'ordre et le dernier état satisfait le but.
        for bits in 0..64u8 {
            let start = Facts(bits);
            for goal in [Goal::Aboard, Goal::Passenger, Goal::EngineOn, Goal::EngineOff, Goal::Out, Goal::Arrived] {
                let Some(steps) = plan(start, goal) else { continue };
                let mut s = start;
                for skill in &steps {
                    assert!(skill.applicable(s), "{skill:?} inapplicable depuis {s:?} (but {goal:?})");
                    s = skill.apply(s);
                }
                assert!(goal.satisfied(s), "{steps:?} n'atteint pas {goal:?} depuis {start:?}");
            }
        }
    }

    #[test]
    fn the_cheaper_plan_wins_and_it_is_deterministic() {
        let a = p(&[VehicleVisible], Goal::Arrived);
        for _ in 0..20 {
            assert_eq!(p(&[VehicleVisible], Goal::Arrived), a);
        }
        // Aucun plan inutilement long : jamais deux fois la même compétence d'affilée.
        let steps = a.unwrap();
        assert!(steps.windows(2).all(|w| w[0] != w[1]));
    }
}
