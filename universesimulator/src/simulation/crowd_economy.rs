//! Wiring of the crowd's economy (`population::economy`) in the population step: which villages have it on, how much of
//! their work they can do, and their ledgers. In observation: figures of the village's fund only, no call to economie
//! nor inventory. With `crowd_economy` off everywhere (the default) it reads and writes nothing.

use std::collections::HashMap;

use uuid::Uuid;

use crate::db::{catalog::{self, Federation}, population as db, world::{self, Village}};
use crate::error::Result;
use crate::population::{economy::{self, Need, Purse, Staff}, Cohorts, Settings};

/// The flows that are work (the world file's `source`): without their goods, nothing is produced.
pub const WORK_SOURCE: &str = "industry";

#[derive(Default)]
pub struct Ledgers {
    purses: HashMap<Uuid, Purse>,
    /// What the power brings to each village at each step, in credits.
    convoys: HashMap<Uuid, i64>,
    hours_per_step: f64,
}

impl Ledgers {
    /// `steps` steps of `hours_per_step` game hours are about to be played.
    pub async fn load(pool: &sqlx::PgPool, federations: &[Federation], villages: &[Village], settings: &[Settings], hours_per_step: f64, steps: u64) -> Result<Self> {
        let on: Vec<(Uuid, &Settings)> = villages.iter().zip(settings).filter(|(_, s)| s.get("crowd_economy") >= 1.0).map(|(v, s)| (v.id, s)).collect();
        if on.is_empty() || steps == 0 {
            return Ok(Self::default());
        }
        let mut stock: HashMap<(Uuid, Uuid), i64> = HashMap::new();
        for l in world::list_stock_levels(pool, None, None).await? {
            *stock.entry((l.village_id, l.resource_id)).or_default() += l.available();
        }
        let mut needs: HashMap<Uuid, HashMap<Uuid, f64>> = HashMap::new();
        for fed in federations {
            for f in world::list_flows(pool, None, Some(fed.id)).await? {
                if f.source == WORK_SOURCE && f.rate_per_hour < 0.0 {
                    *needs.entry(f.village_id).or_default().entry(f.resource_id).or_default() -= f.rate_per_hour;
                }
            }
        }
        let mut purses = db::load_purses(pool).await?;
        let hours = hours_per_step * steps as f64;
        let price: HashMap<Uuid, f64> = catalog::list_resources(pool).await?.into_iter().map(|r| (r.id, r.base_price)).collect();
        let mut convoys = HashMap::new();
        let purses = on
            .into_iter()
            .map(|(id, s)| {
                let mut purse = purses.remove(&id).unwrap_or_default();
                let goods: Vec<Need> = needs
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|(r, rate)| Need {
                        available: stock.get(&(id, *r)).copied().unwrap_or(0),
                        per_hour: *rate,
                        price: price.get(r).copied().unwrap_or(0.0),
                    })
                    .collect();
                let (activity, brought) = economy::activity(&goods, hours, s);
                purse.activity = activity;
                convoys.insert(id, brought / steps as i64);
                (id, purse)
            })
            .collect();
        Ok(Self { purses, convoys, hours_per_step })
    }

    pub fn step(&mut self, village: Uuid, cohorts: &Cohorts, fund: &mut i64, s: &Settings) {
        if let Some(purse) = self.purses.get_mut(&village) {
            let activity = purse.activity;
            purse.convoys = purse.convoys.saturating_add(self.convoys.get(&village).copied().unwrap_or(0));
            economy::step(fund, purse, &Staff::of(cohorts, s), activity, self.hours_per_step, s);
        }
    }

    /// After the rosters: the row of a village's fund is theirs.
    pub async fn save(&self, conn: &mut sqlx::PgConnection) -> Result<()> {
        if self.purses.is_empty() {
            return Ok(());
        }
        db::save_purses(conn, &self.purses).await
    }
}
