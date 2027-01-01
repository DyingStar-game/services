//! What the game servers hold (`game_servers`, `caves`), as they last said it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{types::Json, PgPool};

use crate::error::Result;

/// A box of the planet's frame (metres).
#[derive(Debug, Serialize, Deserialize)]
pub struct Bounds {
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub min_z: f64,
    pub max_z: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Zone {
    /// The planet's name in the game; None: open space.
    pub planet: Option<String>,
    /// None: the whole of it.
    pub bounds: Option<Bounds>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameServer {
    pub name: String,
    pub players: i32,
    pub zones: Vec<Zone>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Cave {
    pub planet: String,
    pub id: String,
    /// Its name, mouth, rooms and galleries, as the game works them out.
    #[serde(flatten)]
    pub plan: Value,
}

pub async fn save(pool: &PgPool, server: &GameServer, caves: &[Cave]) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_servers (name, players, zones) VALUES ($1, $2, $3)
         ON CONFLICT (name) DO UPDATE SET players = $2, zones = $3, seen_at = now()",
    )
    .bind(&server.name).bind(server.players).bind(Json(&server.zones))
    .execute(&mut *tx).await?;
    for cave in caves {
        sqlx::query(
            "INSERT INTO caves (planet, id, plan) VALUES ($1, $2, $3)
             ON CONFLICT (planet, id) DO UPDATE SET plan = $3, seen_at = now()",
        )
        .bind(&cave.planet).bind(&cave.id).bind(Json(&cave.plan))
        .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The servers heard of in the last minute and a half: the others are gone.
pub async fn servers(pool: &PgPool) -> Result<Vec<GameServer>> {
    let rows: Vec<(String, i32, Json<Vec<Zone>>)> = sqlx::query_as(
        "SELECT name, players, zones FROM game_servers WHERE seen_at > now() - interval '90 seconds' ORDER BY name",
    )
    .fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(name, players, Json(zones))| GameServer { name, players, zones }).collect())
}

/// The caves of each planet as last reported, kept while no server runs; one no longer reported
/// while others of its planet are is gone.
pub async fn caves(pool: &PgPool) -> Result<Vec<Cave>> {
    let rows: Vec<(String, String, Json<Value>)> = sqlx::query_as(
        "SELECT planet, id, plan FROM caves c WHERE seen_at > (SELECT max(seen_at) FROM caves o WHERE o.planet = c.planet)
         - interval '10 minutes' ORDER BY planet, id",
    )
    .fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(planet, id, Json(plan))| Cave { planet, id, plan }).collect())
}
