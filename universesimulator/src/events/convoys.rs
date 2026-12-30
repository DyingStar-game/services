//! A convoy of refugees passes: it brings people and takes away those of the one before (`population::events`).

use async_trait::async_trait;

use super::{unix_s, Event, Family, Kind, Plan, Source, Span, Text, VillageHour};
use crate::auth::Right;
use crate::db::{catalog::Federation, planned::PlannedEvent, population, world::Village};
use crate::state::AppState;
use crate::error::Result;
use crate::population::{events, Settings};

pub struct Convoys;
pub const ID: &str = "convoy";
/// The game has it pass at ten o'clock (`CrowdRules.CONVOY_HOUR`); the last newcomers are on their way an hour later.
const HOUR: VillageHour = VillageHour { at: 10.0, lasts: 1.0 };
/// It passes on the day its moment is in: before or after it, by a day of the village at most.
const MARGIN_H: f64 = 48.0;
/// The next one is told two days ahead, and not before the last has passed, at whatever hour of its day.
const APART_H: f64 = events::CONVOY_AHEAD_H + 24.0;

#[async_trait]
impl Source for Convoys {
    fn kind(&self) -> Kind {
        Kind {
            id: ID,
            family: Family::People,
            name: Text { en: "Refugee convoy", fr: "Convoi de r\u{e9}fugi\u{e9}s" },
            foreseen: true,
            plan: Some(Plan {
                right: Right::Narrate,
                ahead_h: events::CONVOY_AHEAD_H,
                apart_h: APART_H,
                village_hour: Some(HOUR.at),
                effect: Text {
                    en: "Refugees come to work in the village, and those who came with the convoy before leave. It is talked of there for days. No money moves.",
                    fr: "Des r\u{e9}fugi\u{e9}s viennent travailler au village, et ceux du convoi pr\u{e9}c\u{e9}dent repartent. On en parle sur place pendant des jours. Aucun argent ne bouge.",
                },
            }),
        }
    }

    fn told(&self, planned: &PlannedEvent, _: &Settings) -> Event {
        Event { to: Some(planned.starts_at.unix_timestamp()), village_hour: Some(HOUR), ..Event::planned(ID, planned) }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let mut all = span.draw(|v, seed, settings| {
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
                    planned: None,
                    run: None,
                })
                .collect()
        });
        all.extend(span.planned(ID, MARGIN_H).map(|(p, settings)| self.told(p, &settings)));
        Ok(all)
    }

    async fn refusal(&self, st: &AppState, _: &Federation, village: &Village) -> Result<Option<&'static str>> {
        let settings = population::load_settings(&st.pool).await?.for_village(village.id, village.village_type.as_deref());
        Ok((settings.get("event_convoy_every_days") <= 0.0).then_some("no refugees work in this village"))
    }
}
