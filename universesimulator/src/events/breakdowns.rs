//! A machine is out of order until a player repairs it (ADR 0020).

use async_trait::async_trait;

use super::{Event, Family, Kind, Plan, Source, Span, Text};
use crate::auth::Right;
use crate::db::{machines, world::Village};
use crate::error::Result;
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
                right: Right::Administer,
                ahead_h: 0.0,
                apart_h: 0.0,
                village_hour: None,
                effect: Text {
                    en: "A machine of the village stops until a player repairs it. The treasury pays the repair 1,500 credits.",
                    fr: "Une machine du village s'arr\u{ea}te jusqu'\u{e0} ce qu'un joueur la r\u{e9}pare. Le tr\u{e9}sor paie la r\u{e9}paration 1 500 cr\u{e9}dits.",
                },
            }),
        }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let open = machines::open_in(&span.st.pool, span.federation.id).await?;
        let known: std::collections::HashSet<_> = span.villages.iter().map(|v| v.id).collect();
        // Those the tick has not begun yet: it does at its next step.
        let waiting = span.planned(ID, super::LONGEST_H).filter(|(p, _)| p.begun_at.is_none()).map(|(p, _)| Event {
            id: p.id.to_string(),
            kind: ID,
            village_id: p.village_id,
            from: p.starts_at.unix_timestamp(),
            to: None,
            village_hour: None,
            subject: None,
            planned: Some(p.id),
        });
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
                    subject: Some(Text { en: name.en, fr: name.fr }),
                    planned: None,
                }
            })
            .chain(waiting)
            .collect())
    }

    async fn refusal(&self, st: &AppState, village: &Village) -> Result<Option<&'static str>> {
        Ok(machines::to_break_in(&st.pool, village.id).await?.is_none().then_some("no machine to break in this village, or one is broken already"))
    }
}
