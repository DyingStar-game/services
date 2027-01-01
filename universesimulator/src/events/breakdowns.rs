//! A machine is out of order until a player repairs it (ADR 0020).

use async_trait::async_trait;

use super::{Event, Family, Kind, Plan, Source, Span, Subject, Text};
use crate::db::{catalog::Federation, machines, planned::PlannedEvent, world::Village};
use crate::error::Result;
use crate::population::Settings;
use crate::simulation::breakdowns::machine_name;
use crate::state::AppState;

pub struct Breakdowns;
pub const ID: &str = "breakdown";

#[async_trait]
impl Source for Breakdowns {
    fn kind(&self) -> Kind {
        Kind {
            id: ID,
            family: Family::Technical,
            name: Text { en: "Breakdown", fr: "Panne" },
            foreseen: false,
            plan: Some(Plan {
                ahead_h: 0.0,
                apart_h: 0.0,
                village_hour: None,
                stoppable: false,
                effect: Text {
                    en: "A machine of the village stops until a player repairs it. The treasury pays the repair 1,500 credits.",
                    fr: "Une machine du village s'arr\u{ea}te jusqu'\u{e0} ce qu'un joueur la r\u{e9}pare. Le tr\u{e9}sor paie la r\u{e9}paration 1 500 cr\u{e9}dits.",
                },
            }),
        }
    }

    fn told(&self, planned: &PlannedEvent, _: &Settings) -> Event {
        Event::planned(ID, planned)
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let open = machines::open_in(&span.st.pool, span.federation.id).await?;
        let known: std::collections::HashSet<_> = span.villages.iter().map(|v| v.id).collect();
        // Those that have not begun: they do in a few seconds.
        let waiting = span.planned(ID, super::LONGEST_H).filter(|(p, _)| p.begun_at.is_none()).map(|(p, settings)| self.told(p, &settings));
        Ok(open
            .into_iter()
            .filter(|b| known.contains(&b.village_id))
            .map(|b| {
                let name = machine_name(&b.kind);
                Event {
                    id: b.id.to_string(),
                    kind: ID,
                    village_id: b.village_id,
                    from: b.broken_at.unix_timestamp(),
                    to: None,
                    village_hour: None,
                    subject: Some(Subject { en: name.en.into(), fr: name.fr.into() }),
                    planned: None,
                    run: None,
                }
            })
            .chain(waiting)
            .collect())
    }

    async fn refusal(&self, st: &AppState, _: &Federation, village: &Village) -> Result<Option<&'static str>> {
        Ok(machines::to_break_in(&st.pool, village.id).await?.is_none().then_some("no machine to break in this village, or one is broken already"))
    }

    fn begins_ahead_h(&self) -> Option<f64> {
        Some(0.0)
    }

    /// The next tick offers its repair.
    async fn begin(&self, st: &AppState, _: &Federation, village: &Village, _: &PlannedEvent, _: i64) -> Result<()> {
        // One may have broken by itself since it was planned: the village has its breakdown.
        if let Some(machine) = machines::to_break_in(&st.pool, village.id).await? {
            machines::break_machine(&st.pool, machine).await?;
        }
        Ok(())
    }
}
