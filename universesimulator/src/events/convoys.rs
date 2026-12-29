//! A convoy of refugees passes: it brings people and takes away those of the one before (`population::events`).

use async_trait::async_trait;

use super::{unix_s, Event, Family, Kind, Source, Span, Text, VillageHour};
use crate::error::Result;
use crate::population::events;

pub struct Convoys;
const ID: &str = "convoy";
/// The game has it pass at ten o'clock (`CrowdRules.CONVOY_HOUR`); the last newcomers are on their way an hour later.
const HOUR: VillageHour = VillageHour { at: 10.0, lasts: 1.0 };
/// It passes on the day its moment is in: before or after it, by a day of the village at most.
const MARGIN_H: f64 = 48.0;

#[async_trait]
impl Source for Convoys {
    fn kind(&self) -> Kind {
        Kind { id: ID, family: Family::People, name: Text { en: "Refugee convoy", fr: "Convoi de r\u{e9}fugi\u{e9}s" }, foreseen: true }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        Ok(span.draw(|v, seed, settings| {
            events::convoys(seed, v.id.as_u128(), span.from_h - MARGIN_H, span.to_h + MARGIN_H, settings)
                .into_iter()
                .map(|at| Event {
                    id: format!("{ID}/{}/{}", v.id, unix_s(at)),
                    kind: ID,
                    village_id: v.id,
                    from: unix_s(at),
                    to: Some(unix_s(at)),
                    village_hour: Some(HOUR),
                    subject: None,
                })
                .collect()
        }))
    }
}
