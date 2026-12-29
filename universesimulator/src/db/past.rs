//! What the villages held and how many lived there, at evenly spread instants of the history kept (ADR 0026).

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::error::Result;

/// At most this many instants, however long the time looked at.
const MOST_FRAMES: i64 = 96;
/// Minutes between two instants: the first that fits.
const STEPS_MIN: [i64; 8] = [15, 30, 60, 120, 240, 360, 720, 1440];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    pub step_minutes: i64,
    /// Oldest first; the instants before anything was written down are left out.
    pub times: Vec<String>,
    pub villages: Vec<PastVillage>,
}

/// One value for each instant; none when nothing was written down around it.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PastVillage {
    pub village_id: Uuid,
    /// The count of its day.
    pub population: Vec<Option<i64>>,
    pub stocks: Vec<PastStock>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PastStock {
    pub resource_id: Uuid,
    /// Quantity less what was held for deliveries.
    pub available: Vec<Option<i64>>,
}

/// The step, and the round instants of the last [days] days before [now].
fn instants(now: OffsetDateTime, days: i64) -> (i64, Vec<OffsetDateTime>) {
    let minutes = days * 1440;
    let step = STEPS_MIN.into_iter().find(|s| minutes / s <= MOST_FRAMES).unwrap_or(minutes / MOST_FRAMES);
    let last = now.unix_timestamp() / (step * 60) * (step * 60);
    let times = (0..minutes / step).rev().map(|i| OffsetDateTime::UNIX_EPOCH + Duration::seconds(last - i * step * 60)).collect();
    (step, times)
}

/// Each instant looks its values up through the index, whatever the length of the history.
pub async fn read(pool: &PgPool, federation: Uuid, village: Option<Uuid>, now: OffsetDateTime, days: i64) -> Result<Past> {
    let (step, mut times) = instants(now, days);
    let stocks: Vec<(Uuid, Uuid, Vec<Option<i64>>)> = sqlx::query_as(
        "SELECT village_id, resource_id, array_agg(available ORDER BY at) FROM (
             SELECT w.village_id, s.resource_id, i.at, sum(h.available)::BIGINT AS available
             FROM warehouses w JOIN villages v ON v.id = w.village_id JOIN stock_levels s ON s.warehouse_id = w.id
             CROSS JOIN unnest($3::TIMESTAMPTZ[]) AS i(at)
             LEFT JOIN LATERAL (
                 SELECT quantity - held AS available FROM stock_history
                 WHERE warehouse_id = w.id AND resource_id = s.resource_id AND tick_at <= i.at AND tick_at > i.at - make_interval(mins => $4)
                 ORDER BY tick_at DESC LIMIT 1) h ON true
             WHERE v.federation_id = $1 AND w.active AND ($2::UUID IS NULL OR v.id = $2)
             GROUP BY 1, 2, 3) x
         GROUP BY 1, 2 ORDER BY 1, 2",
    )
    .bind(federation)
    .bind(village)
    .bind(&times)
    .bind(step as i32)
    .fetch_all(pool)
    .await?;
    let people: Vec<(Uuid, Vec<Option<i64>>)> = sqlx::query_as(
        "SELECT v.id, array_agg(p.children + p.adults + p.elders ORDER BY i.at)
         FROM villages v CROSS JOIN unnest($3::TIMESTAMPTZ[]) AS i(at)
         LEFT JOIN population_history p ON p.village_id = v.id AND p.day = (i.at AT TIME ZONE 'UTC')::DATE
         WHERE v.federation_id = $1 AND ($2::UUID IS NULL OR v.id = $2)
         GROUP BY 1 ORDER BY 1",
    )
    .bind(federation)
    .bind(village)
    .bind(&times)
    .fetch_all(pool)
    .await?;
    let known = |values: &Vec<Option<i64>>| values.iter().position(Option::is_some);
    let start = stocks.iter().filter_map(|s| known(&s.2)).chain(people.iter().filter_map(|p| known(&p.1))).min().unwrap_or(times.len());
    times.drain(..start);
    let mut villages: BTreeMap<Uuid, PastVillage> = people
        .into_iter()
        .map(|(id, mut population)| (id, PastVillage { village_id: id, population: population.split_off(start), stocks: vec![] }))
        .collect();
    for (id, resource_id, mut available) in stocks {
        if let Some(v) = villages.get_mut(&id) {
            v.stocks.push(PastStock { resource_id, available: available.split_off(start) });
        }
    }
    let times = times.into_iter().map(|t| t.format(&time::format_description::well_known::Rfc3339).unwrap_or_default()).collect();
    Ok(Past { step_minutes: step, times, villages: villages.into_values().collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_are_round_few_and_end_now() {
        let now = OffsetDateTime::from_unix_timestamp(1_798_585_000).unwrap();
        for days in [1, 3, 7, 14, 90, 400] {
            let (step, times) = instants(now, days);
            assert!(times.len() as i64 <= MOST_FRAMES && times.len() > 40, "{days}: {}", times.len());
            let last = times.last().unwrap();
            assert!(*last <= now && now - *last < Duration::minutes(step), "{days}");
            assert_eq!(last.unix_timestamp() % (step * 60), 0, "{days}");
        }
        assert_eq!(instants(now, 7).0, 120);
    }
}
