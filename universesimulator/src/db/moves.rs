//! Orders to move a player who is in the game (`player_moves`).

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub player_id: Uuid,
    pub planet: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub async fn order(pool: &PgPool, m: &Move, by: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO player_moves (player_id, planet, x, y, z, ordered_by) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (player_id) DO UPDATE SET planet = $2, x = $3, y = $4, z = $5, ordered_by = $6, ordered_at = now()",
    )
    .bind(m.player_id).bind(&m.planet).bind(m.x).bind(m.y).bind(m.z).bind(by)
    .execute(pool).await?;
    Ok(())
}

/// The orders for those a game server holds, each given once. Older than a minute, an order is
/// dropped: nobody is moved long after it was asked.
pub async fn take(pool: &PgPool, held: &[Uuid]) -> Result<Vec<Move>> {
    sqlx::query("DELETE FROM player_moves WHERE ordered_at < now() - interval '1 minute'").execute(pool).await?;
    Ok(sqlx::query_as("DELETE FROM player_moves WHERE player_id = ANY($1) RETURNING player_id, planet, x, y, z")
        .bind(held).fetch_all(pool).await?)
}
