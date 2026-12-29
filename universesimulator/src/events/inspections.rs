//! An officer of the power's police comes with their patrols: the day of the village changes (`population::events`).

use async_trait::async_trait;

use super::{unix_s, Event, Family, Kind, Source, Span, Text};
use crate::error::Result;
use crate::population::events;

pub struct Inspections;
const ID: &str = "inspection";

#[async_trait]
impl Source for Inspections {
    fn kind(&self) -> Kind {
        Kind { id: ID, family: Family::Security, name: Text { en: "Inspection", fr: "Inspection" }, foreseen: true }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        Ok(span.draw(|v, seed, settings| {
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
                })
                .collect()
        }))
    }
}
