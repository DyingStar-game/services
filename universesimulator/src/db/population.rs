//! Population engine storage: settings, clock state, cohorts, daily history.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;
use crate::population::Cohorts;

// ── Settings ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct SettingLayers {
    pub default: HashMap<String, f64>,
    pub by_type: HashMap<String, HashMap<String, f64>>,
    pub by_village: HashMap<Uuid, HashMap<String, f64>>,
}

pub async fn load_settings(pool: &PgPool) -> Result<SettingLayers> {
    let rows: Vec<(String, String, String, f64)> = sqlx::query_as("SELECT scope, scope_key, key, value FROM population_settings").fetch_all(pool).await?;
    let mut out = SettingLayers::default();
    for (scope, scope_key, key, value) in rows {
        match scope.as_str() {
            "default" => {
                out.default.insert(key, value);
            }
            "type" => {
                out.by_type.entry(scope_key).or_default().insert(key, value);
            }
            "village" => {
                if let Ok(id) = scope_key.parse() {
                    out.by_village.entry(id).or_default().insert(key, value);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SettingRow {
    pub scope: String,
    pub scope_key: String,
    pub key: String,
    pub value: f64,
}

pub async fn list_settings(pool: &PgPool) -> Result<Vec<SettingRow>> {
    Ok(sqlx::query_as("SELECT scope, scope_key, key, value FROM population_settings ORDER BY scope, scope_key, key").fetch_all(pool).await?)
}

pub async fn put_setting(pool: &PgPool, scope: &str, scope_key: &str, key: &str, value: f64) -> Result<()> {
    sqlx::query(
        "INSERT INTO population_settings (scope, scope_key, key, value) VALUES ($1, $2, $3, $4)
         ON CONFLICT (scope, scope_key, key) DO UPDATE SET value = $4, updated_at = now()",
    )
    .bind(scope)
    .bind(scope_key)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_setting(pool: &PgPool, scope: &str, scope_key: &str, key: &str) -> Result<bool> {
    Ok(sqlx::query("DELETE FROM population_settings WHERE scope = $1 AND scope_key = $2 AND key = $3")
        .bind(scope)
        .bind(scope_key)
        .bind(key)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

// ── Clock ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub enabled: bool,
    pub seed: i64,
    pub years: f64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_step_at: Option<OffsetDateTime>,
}

pub async fn state(pool: &PgPool) -> Result<State> {
    Ok(sqlx::query_as("SELECT enabled, seed, years, last_step_at FROM population_state WHERE id").fetch_one(pool).await?)
}

pub async fn set_enabled(pool: &PgPool, enabled: bool) -> Result<()> {
    // Starting again does not replay the time it was stopped: the clock restarts at the next step.
    sqlx::query("UPDATE population_state SET enabled = $1, last_step_at = CASE WHEN $1 THEN NULL ELSE last_step_at END WHERE id")
        .bind(enabled)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_seed(pool: &PgPool, seed: i64) -> Result<()> {
    sqlx::query("UPDATE population_state SET seed = $1 WHERE id").bind(seed).execute(pool).await?;
    Ok(())
}

pub async fn save_clock(pool: &PgPool, years: f64, last_step_at: OffsetDateTime) -> Result<()> {
    sqlx::query("UPDATE population_state SET years = $1, last_step_at = $2 WHERE id").bind(years).bind(last_step_at).execute(pool).await?;
    Ok(())
}

// ── Cohorts ──────────────────────────────────────────────────────────────────

pub async fn load_cohorts(pool: &PgPool) -> Result<HashMap<Uuid, Cohorts>> {
    let rows: Vec<(Uuid, String, i64)> = sqlx::query_as("SELECT village_id, stage, count FROM population_cohorts").fetch_all(pool).await?;
    let mut out: HashMap<Uuid, Cohorts> = HashMap::new();
    for (village, stage, count) in rows {
        let c = out.entry(village).or_default();
        match stage.as_str() {
            "child" => c.child = count,
            "adult" => c.adult = count,
            "elder" => c.elder = count,
            _ => {}
        }
    }
    Ok(out)
}

pub async fn save_cohorts(pool: &PgPool, village: Uuid, c: &Cohorts) -> Result<()> {
    for (stage, count) in [("child", c.child), ("adult", c.adult), ("elder", c.elder)] {
        sqlx::query(
            "INSERT INTO population_cohorts (village_id, stage, count) VALUES ($1, $2, $3)
             ON CONFLICT (village_id, stage) DO UPDATE SET count = $3, updated_at = now()",
        )
        .bind(village)
        .bind(stage)
        .bind(count)
        .execute(pool)
        .await?;
    }
    Ok(())
}

// ── History ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Flows {
    pub births: i64,
    pub deaths: i64,
    pub arrivals: i64,
    pub departures: i64,
}

/// One row per village and demographic day: counts at the last step of the day, flows summed over it.
pub async fn record_day(pool: &PgPool, day: time::Date, village: Uuid, c: &Cohorts, f: &Flows) -> Result<()> {
    sqlx::query(
        "INSERT INTO population_history (day, village_id, children, adults, elders, births, deaths, arrivals, departures)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (day, village_id) DO UPDATE SET children = $3, adults = $4, elders = $5,
            births = population_history.births + $6, deaths = population_history.deaths + $7,
            arrivals = population_history.arrivals + $8, departures = population_history.departures + $9",
    )
    .bind(day)
    .bind(village)
    .bind(c.child)
    .bind(c.adult)
    .bind(c.elder)
    .bind(f.births)
    .bind(f.deaths)
    .bind(f.arrivals)
    .bind(f.departures)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    /// ISO date (`YYYY-MM-DD`) of the demographic day.
    pub day: String,
    pub village_id: Uuid,
    pub children: i64,
    pub adults: i64,
    pub elders: i64,
    pub births: i64,
    pub deaths: i64,
    pub arrivals: i64,
    pub departures: i64,
}

pub async fn history(pool: &PgPool, village: Option<Uuid>, limit: i64) -> Result<Vec<HistoryPoint>> {
    Ok(sqlx::query_as(
        "SELECT day::TEXT AS day, village_id, children, adults, elders, births, deaths, arrivals, departures FROM population_history
         WHERE $1::UUID IS NULL OR village_id = $1 ORDER BY day DESC, village_id LIMIT $2",
    )
    .bind(village)
    .bind(limit.clamp(1, 5000))
    .fetch_all(pool)
    .await?)
}
