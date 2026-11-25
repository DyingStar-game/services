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
    /// La position du PNJ est connue (condition pour tirer un point autour de lui).
    PositionKnown,
    /// Arrivé au point de promenade, pas encore reparti.
    AtWalkPoint,
    /// A fait sa pause après une promenade (la promenade est « accomplie »).
    Rested,
    /// Le PNJ a un lieu de travail.
    WorkplaceKnown,
    /// Est à son poste.
    AtWork,
    /// En route vers son poste : le trajet est engagé, la promenade s'efface devant lui.
    HeadingToWork,
}

impl Fact {
    /// Tous les faits, pour énumérer l'espace d'états (tests de propriété).
    pub const ALL: [Fact; 12] = [
        Self::VehicleVisible,
        Self::NearVehicle,
        Self::Aboard,
        Self::Driver,
        Self::EngineOn,
        Self::AtDestination,
        Self::PositionKnown,
        Self::AtWalkPoint,
        Self::Rested,
        Self::WorkplaceKnown,
        Self::AtWork,
        Self::HeadingToWork,
    ];

    const fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// Ensemble de faits vrais (un masque de bits : l'espace d'états est minuscule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Facts(u16);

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
    /// Marcher jusqu'à un point tiré autour de soi (à pied, donc pas en véhicule).
    WalkToPoint,
    /// Rester un moment au point atteint.
    Linger,
    /// Marcher jusqu'au lieu de travail (à pied : on descend d'abord d'un véhicule).
    WalkToWork,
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
    pub const ALL: [Skill; 10] = [
        Self::Approach,
        Self::Board,
        Self::BoardPassenger,
        Self::StartEngine,
        Self::StopEngine,
        Self::Exit,
        Self::DriveTo,
        Self::WalkToPoint,
        Self::Linger,
        Self::WalkToWork,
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
            Self::WalkToPoint => "walk_to_point",
            Self::Linger => "linger",
            Self::WalkToWork => "walk_to_work",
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
            // Promenade : une marche puis une pause. Le cycle se referme tout seul, car
            // repartir efface `Rested`.
            Self::WalkToPoint => SkillDef {
                requires: &[PositionKnown],
                // Le travail passe avant la promenade : en route vers le poste ou à son
                // poste, on ne s'en éloigne pas (sinon les deux actions se volent la main).
                forbids: &[Aboard, AtWalkPoint, HeadingToWork, AtWork],
                adds: &[AtWalkPoint],
                removes: &[Rested, AtWork],
                cost: 5,
            },
            Self::Linger => SkillDef {
                requires: &[AtWalkPoint],
                forbids: &[Rested],
                adds: &[Rested],
                removes: &[AtWalkPoint],
                cost: 1,
            },
            Self::WalkToWork => SkillDef {
                requires: &[WorkplaceKnown],
                forbids: &[Aboard, AtWork],
                adds: &[AtWork],
                removes: &[AtWalkPoint, Rested, HeadingToWork],
                cost: 5,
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
    /// Avoir fait une promenade complète (marche + pause).
    Strolled,
    /// Être à son poste de travail.
    Working,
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
            Self::Strolled => s.has(Fact::Rested),
            Self::Working => s.has(Fact::AtWork),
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

    const ALL_GOALS: [Goal; 8] = [
        Goal::Aboard,
        Goal::Passenger,
        Goal::EngineOn,
        Goal::EngineOff,
        Goal::Out,
        Goal::Arrived,
        Goal::Strolled,
        Goal::Working,
    ];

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
        for bits in 0..(1u16 << Fact::ALL.len()) {
            let start = Facts(bits);
            for goal in ALL_GOALS {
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
    fn fact_all_lists_every_fact_once_and_in_bit_order() {
        for (i, f) in Fact::ALL.iter().enumerate() {
            assert_eq!(f.bit(), 1 << i, "{f:?} n'est pas à sa place dans Fact::ALL");
        }
        assert!(Fact::ALL.len() <= 16, "Facts est un u16");
    }

    #[test]
    fn a_stroll_is_a_walk_then_a_pause_and_the_cycle_closes() {
        assert_eq!(p(&[PositionKnown], Goal::Strolled), Some(vec![WalkToPoint, Linger]));
        // Arrivé au point : il ne reste que la pause.
        assert_eq!(p(&[PositionKnown, AtWalkPoint], Goal::Strolled), Some(vec![Linger]));
        // Promenade finie : le but est atteint ; repartir en refait une.
        assert_eq!(p(&[PositionKnown, Rested], Goal::Strolled), Some(vec![]));
        assert!(!Goal::Strolled.satisfied(WalkToPoint.apply(Facts::of(&[PositionKnown, Rested]))));
        // Sans position connue, pas de point à tirer.
        assert_eq!(p(&[], Goal::Strolled), None);
    }

    #[test]
    fn nobody_strolls_from_a_vehicle_seat_without_getting_out_first() {
        let plan = p(&[PositionKnown, Aboard, Driver], Goal::Strolled).unwrap();
        assert_eq!(plan.first(), Some(&Exit));
        assert_eq!(plan, vec![Exit, WalkToPoint, Linger]);
    }

    #[test]
    fn going_to_work_needs_a_workplace_and_steps_out_of_a_vehicle_first() {
        assert_eq!(p(&[WorkplaceKnown], Goal::Working), Some(vec![WalkToWork]));
        assert_eq!(p(&[], Goal::Working), None, "pas de lieu de travail");
        assert_eq!(p(&[WorkplaceKnown, AtWork], Goal::Working), Some(vec![]));
        assert_eq!(
            p(&[WorkplaceKnown, Aboard, Driver, EngineOn], Goal::Working),
            Some(vec![Exit, WalkToWork])
        );
    }

    #[test]
    fn a_stroll_gives_way_to_work_on_the_way_and_at_the_post() {
        // Sans cela, promenade et trajet au travail se disputaient l'emplacement à chaque tick.
        assert_eq!(p(&[PositionKnown, HeadingToWork], Goal::Strolled), None);
        assert_eq!(p(&[PositionKnown, AtWork], Goal::Strolled), None);
        // Le travail, lui, ne cède pas à une promenade en cours.
        assert_eq!(p(&[WorkplaceKnown, AtWalkPoint], Goal::Working), Some(vec![WalkToWork]));
        assert_eq!(p(&[WorkplaceKnown, HeadingToWork], Goal::Working), Some(vec![WalkToWork]));
    }

    #[test]
    fn a_new_chain_leaves_the_vehicle_plans_untouched() {
        // Les compétences de marche ne s'invitent jamais dans un plan de conduite.
        for goal in [Goal::Aboard, Goal::Passenger, Goal::EngineOn, Goal::EngineOff, Goal::Out, Goal::Arrived] {
            for bits in 0..(1u16 << Fact::ALL.len()) {
                if let Some(steps) = plan(Facts(bits), goal) {
                    assert!(
                        !steps.iter().any(|s| matches!(s, WalkToPoint | Linger | WalkToWork)),
                        "{goal:?} depuis {bits:b} : {steps:?}"
                    );
                }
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
