//! An officer of the power's police comes with their patrols: the day of the village changes (`population::events`).

use async_trait::async_trait;

use super::{unix_s, Event, Family, Kind, Plan, Source, Span, Text};
use crate::auth::Right;
use crate::error::Result;
use crate::db::planned::PlannedEvent;
use crate::population::{events, Settings};

pub struct Inspections;
pub const ID: &str = "inspection";

#[async_trait]
impl Source for Inspections {
    fn kind(&self) -> Kind {
        Kind {
            id: ID,
            family: Family::Security,
            name: Text { en: "Inspection", fr: "Inspection" },
            foreseen: true,
            plan: Some(Plan {
                right: Right::Narrate,
                ahead_h: events::AHEAD_H,
                apart_h: 24.0,
                village_hour: None,
                effect: Text {
                    en: "An officer and their patrols come to the village: its people change their day while they are there. No money moves.",
                    fr: "Un officier et ses patrouilles viennent au village : les habitants changent leur journ\u{e9}e tant qu'ils sont l\u{e0}. Aucun argent ne bouge.",
                },
            }),
        }
    }

    fn told(&self, planned: &PlannedEvent, settings: &Settings) -> Event {
        let to = planned.starts_at.unix_timestamp() + unix_s(settings.get("event_inspection_hours"));
        Event { to: Some(to), ..Event::planned(ID, planned) }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let mut all = span.draw(|v, seed, settings| {
            events::inspections(seed, v.id.as_u128(), span.from_h, span.to_h, settings)
                .into_iter()
                .map(|(from, to)| Event {
                    id: format!("{ID}/{}/{}", v.id, unix_s(from)),
                    kind: ID,
                    village_id: v.id,
                    from: unix_s(from),
                    to: Some(unix_s(to)),
                    village_hour: None,
                    subject: None,
                    planned: None,
                    run: None,
                })
                .collect()
        });
        all.extend(span.planned(ID, super::LONGEST_H).map(|(p, settings)| self.told(p, &settings)).filter(|e| e.to > Some(unix_s(span.from_h))));
        Ok(all)
    }
}
