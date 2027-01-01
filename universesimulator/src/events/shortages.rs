//! A village runs out of a good at once; the supply orders and their missions bring it back (ADR 0032).

use std::collections::HashMap;

use async_trait::async_trait;
use tracing::warn;
use uuid::Uuid;

use super::{Event, Family, Kind, Plan, Source, Span, Subject, Text};
use crate::clients::Holder;
use crate::db::{catalog::{self, Federation}, planned::{self, PlannedEvent}, world::{self, Village}};
use crate::error::Result;
use crate::population::Settings;
use crate::simulation::stocks;
use crate::state::AppState;

pub struct Shortages;
pub const ID: &str = "shortage";

#[async_trait]
impl Source for Shortages {
    fn kind(&self) -> Kind {
        Kind {
            id: ID,
            family: Family::Technical,
            name: Text { en: "Shortage", fr: "P\u{e9}nurie" },
            foreseen: false,
            plan: Some(Plan {
                ahead_h: 0.0,
                apart_h: 24.0,
                village_hour: None,
                stoppable: false,
                effect: Text {
                    en: "The good the village has most of runs out at once. Deliveries are ordered to bring it back above its threshold, paid by the treasury as usual.",
                    fr: "Le bien dont le village a le plus s'\u{e9}puise d'un coup. Des livraisons sont command\u{e9}es pour revenir au-dessus de son seuil, pay\u{e9}es par le tr\u{e9}sor comme d'habitude.",
                },
            }),
        }
    }

    fn told(&self, planned: &PlannedEvent, _: &Settings) -> Event {
        Event::planned(ID, planned)
    }

    /// Those that wait, and those whose good is not back yet.
    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let names: HashMap<Uuid, Subject> = catalog::list_resources(&span.st.pool)
            .await?
            .into_iter()
            .map(|r| (r.id, Subject { fr: r.name_fr.unwrap_or_else(|| r.name.clone()), en: r.name }))
            .collect();
        Ok(span
            .planned(ID, super::LONGEST_H)
            .filter(|(p, _)| p.over_at.is_none())
            .map(|(p, settings)| Event { subject: p.resource_id.and_then(|r| names.get(&r).cloned()), ..self.told(p, &settings) })
            .collect())
    }

    async fn refusal(&self, st: &AppState, _: &Federation, village: &Village) -> Result<Option<&'static str>> {
        Ok(world::best_stocked(&st.pool, village.id).await?.is_none().then_some("this village has no good above its threshold to run out of"))
    }

    fn begins_ahead_h(&self) -> Option<f64> {
        Some(0.0)
    }

    async fn begin(&self, st: &AppState, _: &Federation, village: &Village, event: &PlannedEvent, _: i64) -> Result<()> {
        // Nothing left to run out of since it was planned: the village has its shortage.
        let chosen = match event.resource_id {
            // Tried again after a failure: it goes on with the same good.
            Some(id) => Some(id),
            None => world::best_stocked(&st.pool, village.id).await?,
        };
        let Some(resource) = catalog::list_resources(&st.pool).await?.into_iter().find(|r| Some(r.id) == chosen) else { return Ok(()) };
        planned::set_resource(&st.pool, event.id, resource.id).await?;
        let warehouses: Vec<Uuid> = stocks::village_warehouses(st, village.id, None).await?.iter().map(|w| w.id).collect();
        let mut levels = stocks::refresh_warehouses(st, &warehouses, std::slice::from_ref(&resource)).await?;
        for ((warehouse, _), level) in &mut levels {
            // What is held for a delivery leaves with it.
            let gone = level.available();
            if gone <= 0 {
                continue;
            }
            match st.clients.inventory.debit(Holder::warehouse(*warehouse), &resource.inventory_good_type, gone).await {
                Ok(()) => level.quantity -= gone,
                Err(e) => warn!(%warehouse, resource = %resource.code, error = %e, "shortage: this warehouse keeps its goods"),
            }
        }
        stocks::write(st, levels).await
    }
}
