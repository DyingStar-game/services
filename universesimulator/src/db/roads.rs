//! The road of the game each route follows (ADR 0025).

use std::collections::HashMap;

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::Result;
use crate::roads::Pair;

/// The road a route follows, from its first village to its second.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Road {
    pub route_id: Uuid,
    pub metres: f64,
    /// `lat, lon, lat, lon…` in degrees.
    pub line: Vec<f64>,
}

const OF_FEDERATION: &str = "EXISTS (SELECT 1 FROM villages v WHERE v.id = r.from_village_id AND v.federation_id = $1)";

/// What the roads of a federation were last worked out from; None: never.
pub async fn key(pool: &PgPool, federation: Uuid) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT roads_key FROM federations WHERE id = $1").bind(federation).fetch_one(pool).await?)
}

pub async fn lengths(pool: &PgPool, federation: Uuid) -> Result<HashMap<Pair, f64>> {
    let rows: Vec<(Uuid, Uuid, f64)> = sqlx::query_as(&format!(
        "SELECT LEAST(from_village_id, to_village_id), GREATEST(from_village_id, to_village_id), road_m
         FROM travel_routes r WHERE road_m IS NOT NULL AND {OF_FEDERATION}"
    ))
    .bind(federation)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(a, b, m)| ((a, b), m)).collect())
}

/// The roads the active routes follow; None when nothing is known of the roads.
pub async fn list(pool: &PgPool, federation: Uuid) -> Result<Option<Vec<Road>>> {
    if key(pool, federation).await?.is_none() {
        return Ok(None);
    }
    Ok(Some(
        sqlx::query_as(&format!(
            "SELECT id AS route_id, road_m AS metres, road_line AS line FROM travel_routes r
             WHERE active AND road_m IS NOT NULL AND road_line IS NOT NULL AND {OF_FEDERATION} ORDER BY created_at, id"
        ))
        .bind(federation)
        .fetch_all(pool)
        .await?,
    ))
}

/// Writes the roads of all the routes of a federation, each given from its pair's first village.
pub async fn replace(pool: &PgPool, federation: Uuid, key: &str, roads: &[(Pair, f64, Vec<f64>)]) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(&format!("UPDATE travel_routes r SET road_m = NULL, road_line = NULL WHERE road_m IS NOT NULL AND {OF_FEDERATION}"))
        .bind(federation)
        .execute(&mut *tx)
        .await?;
    for ((a, b), metres, line) in roads {
        let back: Vec<f64> = line.chunks_exact(2).rev().flatten().copied().collect();
        for (from, to, line) in [(a, b, line), (b, a, &back)] {
            sqlx::query("UPDATE travel_routes SET road_m = $3, road_line = $4 WHERE from_village_id = $1 AND to_village_id = $2")
                .bind(from)
                .bind(to)
                .bind(metres)
                .bind(line)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("UPDATE federations SET roads_key = $2 WHERE id = $1").bind(federation).bind(key).execute(&mut *tx).await?;
    Ok(tx.commit().await?)
}
