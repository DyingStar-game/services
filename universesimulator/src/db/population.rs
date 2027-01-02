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

impl SettingLayers {
    /// The settings of one village: default, then its type, then its own.
    pub fn for_village(&self, id: Uuid, village_type: Option<&str>) -> crate::population::Settings {
        let empty = HashMap::new();
        let ty = village_type.and_then(|t| self.by_type.get(t)).unwrap_or(&empty);
        crate::population::Settings::layered(&[&self.default, ty, self.by_village.get(&id).unwrap_or(&empty)])
    }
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

/// A setting the world file proposes: what somebody has set since stays.
pub async fn propose_setting(pool: &PgPool, scope: &str, scope_key: &str, key: &str, value: f64) -> Result<bool> {
    Ok(sqlx::query("INSERT INTO population_settings (scope, scope_key, key, value) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING")
        .bind(scope)
        .bind(scope_key)
        .bind(key)
        .bind(value)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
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

pub async fn save_clock(db: &mut sqlx::PgConnection, years: f64, last_step_at: OffsetDateTime) -> Result<()> {
    sqlx::query("UPDATE population_state SET years = $1, last_step_at = $2 WHERE id").bind(years).bind(last_step_at).execute(db).await?;
    Ok(())
}

// ── Cohorts ──────────────────────────────────────────────────────────────────

/// Whether an active village has no cohorts yet: the engine has not founded it.
pub async fn has_unfounded_village(pool: &PgPool) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM villages v WHERE v.active AND NOT EXISTS (SELECT 1 FROM population_cohorts c WHERE c.village_id = v.id))")
        .fetch_one(pool)
        .await?)
}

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

pub async fn save_cohorts(db: &mut sqlx::PgConnection, village: Uuid, c: &Cohorts) -> Result<()> {
    for (stage, count) in [("child", c.child), ("adult", c.adult), ("elder", c.elder)] {
        sqlx::query(
            "INSERT INTO population_cohorts (village_id, stage, count) VALUES ($1, $2, $3)
             ON CONFLICT (village_id, stage) DO UPDATE SET count = $3, updated_at = now()",
        )
        .bind(village)
        .bind(stage)
        .bind(count)
        .execute(&mut *db)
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
pub async fn record_day(db: &mut sqlx::PgConnection, day: time::Date, village: Uuid, c: &Cohorts, f: &Flows) -> Result<()> {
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
    .execute(db)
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

// ── Notables, funds, posts ───────────────────────────────────────────────────

use crate::population::economy::Purse;
use crate::population::roster::{Person, Post, Roster};

pub async fn load_rosters(pool: &PgPool) -> Result<HashMap<Uuid, Roster>> {
    let mut out: HashMap<Uuid, Roster> = HashMap::new();
    type PersonRow = (Uuid, Uuid, f64, Option<Uuid>, Option<Uuid>, i64, Option<f64>);
    let people: Vec<PersonRow> = sqlx::query_as(
        "SELECT id, village_id, born_years, parent_a, parent_b, wealth_share, (traits->>'character')::DOUBLE PRECISION
         FROM notables WHERE died_years IS NULL ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await?;
    for (id, village, born_years, a, b, wealth, character) in people {
        out.entry(village).or_default().people.push(Person {
            id: id.as_u128(),
            born_years,
            died_years: None,
            parents: [a.map(|u| u.as_u128()), b.map(|u| u.as_u128())],
            wealth,
            character: character.unwrap_or(0.5),
            is_new: false,
            dirty: false,
        });
    }
    let funds: Vec<(Uuid, i64)> = sqlx::query_as("SELECT village_id, anonymous_share FROM village_funds").fetch_all(pool).await?;
    for (village, share) in funds {
        out.entry(village).or_default().anonymous_share = share;
    }
    for p in list_posts(pool, None).await? {
        out.entry(p.village_id).or_default().posts.push(Post { name: p.post, holder: p.holder.map(|u| u.as_u128()), vacant_since_years: p.vacant_since_years, dirty: false });
    }
    Ok(out)
}

/// Writes back what changed, a few statements per village whatever the number of people (the cost of a tick
/// is the round trips to the database, not the rows). A new notable may name a parent that is new too: one
/// statement checks its foreign keys at its end, so they hold whatever the order inside it.
pub async fn save_roster(db: &mut sqlx::PgConnection, village: Uuid, r: &Roster) -> Result<()> {
    let new: Vec<&Person> = r.people.iter().filter(|p| p.is_new).collect();
    if !new.is_empty() {
        sqlx::query(
            "INSERT INTO notables (id, village_id, born_years, died_years, traits, parent_a, parent_b, wealth_share)
             SELECT id, $1, born, died, jsonb_build_object('character', character), parent_a, parent_b, wealth
             FROM UNNEST($2::UUID[], $3::DOUBLE PRECISION[], $4::DOUBLE PRECISION[], $5::DOUBLE PRECISION[], $6::UUID[], $7::UUID[], $8::BIGINT[])
                  AS t(id, born, died, character, parent_a, parent_b, wealth)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(village)
        .bind(new.iter().map(|p| Uuid::from_u128(p.id)).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.born_years).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.died_years).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.character).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.parents[0].map(Uuid::from_u128)).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.parents[1].map(Uuid::from_u128)).collect::<Vec<_>>())
        .bind(new.iter().map(|p| p.wealth).collect::<Vec<_>>())
        .execute(&mut *db)
        .await?;
    }
    let changed: Vec<&Person> = r.people.iter().filter(|p| p.dirty && !p.is_new).collect();
    if !changed.is_empty() {
        sqlx::query(
            "UPDATE notables n SET died_years = t.died, wealth_share = t.wealth
             FROM UNNEST($1::UUID[], $2::DOUBLE PRECISION[], $3::BIGINT[]) AS t(id, died, wealth) WHERE n.id = t.id",
        )
        .bind(changed.iter().map(|p| Uuid::from_u128(p.id)).collect::<Vec<_>>())
        .bind(changed.iter().map(|p| p.died_years).collect::<Vec<_>>())
        .bind(changed.iter().map(|p| p.wealth).collect::<Vec<_>>())
        .execute(&mut *db)
        .await?;
    }
    sqlx::query(
        "INSERT INTO village_funds (village_id, anonymous_share, to_commune) VALUES ($1, $2, $3)
         ON CONFLICT (village_id) DO UPDATE SET anonymous_share = $2, to_commune = village_funds.to_commune + $3, updated_at = now()",
    )
    .bind(village)
    .bind(r.anonymous_share)
    .bind(r.to_commune)
    .execute(&mut *db)
    .await?;
    let posts: Vec<&Post> = r.posts.iter().filter(|p| p.dirty).collect();
    upsert_posts(
        db,
        village,
        &posts.iter().map(|p| (p.name.as_str(), p.holder.map(Uuid::from_u128), p.vacant_since_years)).collect::<Vec<_>>(),
    )
    .await
}

/// The ledger of a village's crowd (`population::economy`), with its fund.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct EconomyRow {
    pub village_id: Uuid,
    pub fund: i64,
    pub coupons: i64,
    pub wages_paid: i64,
    pub spent: i64,
    pub imported: i64,
    pub convoys: i64,
    pub coupons_issued: i64,
    pub coupons_spent: i64,
    pub activity: f64,
    pub hardship: f64,
}

pub async fn list_economy(pool: &PgPool, village: Option<Uuid>) -> Result<Vec<EconomyRow>> {
    Ok(sqlx::query_as(
        "SELECT village_id, anonymous_share AS fund, coupons, wages_paid, spent, imported, convoys, coupons_issued, coupons_spent, activity, hardship
         FROM village_funds WHERE ($1::UUID IS NULL OR village_id = $1) ORDER BY village_id",
    )
    .bind(village)
    .fetch_all(pool)
    .await?)
}

/// The accounts of a power with its crowd, in credits: every one that left it is somewhere.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PowerBooks {
    pub federation_id: Uuid,
    pub code: String,
    /// What it paid out: the wages, and the goods its convoys brought.
    pub wages_paid: i64,
    pub convoys: i64,
    /// What came back: lodging and its shops.
    pub returned: i64,
    /// What it must issue or earn elsewhere: paid out less returned.
    pub to_issue: i64,
    /// Where that is: off the planet, or with the inhabitants (and what they left to their village).
    pub abroad: i64,
    pub held: i64,
    /// `to_issue - abroad - held`: 0, or somebody made or lost money.
    pub unaccounted: i64,
}

pub async fn power_books(pool: &PgPool) -> Result<Vec<PowerBooks>> {
    Ok(sqlx::query_as(
        "SELECT *, to_issue - abroad - held AS unaccounted FROM (
            SELECT f.id AS federation_id, f.code, sum(v.wages_paid)::BIGINT AS wages_paid, sum(v.convoys)::BIGINT AS convoys,
                   sum(v.spent)::BIGINT AS returned, sum(v.wages_paid + v.convoys - v.spent)::BIGINT AS to_issue,
                   sum(v.imported + v.convoys)::BIGINT AS abroad,
                   sum(v.anonymous_share + v.to_commune + COALESCE(n.wealth, 0))::BIGINT AS held
            FROM village_funds v JOIN villages w ON w.id = v.village_id JOIN federations f ON f.id = w.federation_id
            LEFT JOIN (SELECT village_id, sum(wealth_share) AS wealth FROM notables WHERE died_years IS NULL GROUP BY village_id) n
                   ON n.village_id = v.village_id
            GROUP BY f.id, f.code) b ORDER BY code",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn load_purses(pool: &PgPool) -> Result<HashMap<Uuid, Purse>> {
    Ok(list_economy(pool, None)
        .await?
        .into_iter()
        .map(|r| {
            let purse = Purse {
                coupons: r.coupons,
                wages: r.wages_paid,
                spent: r.spent,
                imported: r.imported,
                convoys: r.convoys,
                coupons_issued: r.coupons_issued,
                coupons_spent: r.coupons_spent,
                activity: r.activity,
                hardship: r.hardship,
            };
            (r.village_id, purse)
        })
        .collect())
}

/// One statement whatever the number of villages. The fund itself is saved with the roster.
pub async fn save_purses(db: &mut sqlx::PgConnection, purses: &HashMap<Uuid, Purse>) -> Result<()> {
    let (ids, p): (Vec<Uuid>, Vec<&Purse>) = purses.iter().map(|(id, p)| (*id, p)).unzip();
    sqlx::query(
        "UPDATE village_funds f SET coupons = t.coupons, wages_paid = t.wages, spent = t.spent, imported = t.imported,
            coupons_issued = t.issued, coupons_spent = t.used, activity = t.activity, hardship = t.hardship, convoys = t.convoys
         FROM UNNEST($1::UUID[], $2::BIGINT[], $3::BIGINT[], $4::BIGINT[], $5::BIGINT[], $6::BIGINT[], $7::BIGINT[], $8::DOUBLE PRECISION[], $9::DOUBLE PRECISION[], $10::BIGINT[])
              AS t(id, coupons, wages, spent, imported, issued, used, activity, hardship, convoys)
         WHERE f.village_id = t.id",
    )
    .bind(ids)
    .bind(p.iter().map(|p| p.coupons).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.wages).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.spent).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.imported).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.coupons_issued).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.coupons_spent).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.activity).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.hardship).collect::<Vec<_>>())
    .bind(p.iter().map(|p| p.convoys).collect::<Vec<_>>())
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NotableRow {
    pub id: Uuid,
    pub village_id: Uuid,
    pub born_years: f64,
    pub died_years: Option<f64>,
    pub appearance_uuid: Uuid,
    pub traits: serde_json::Value,
    pub parent_a: Option<Uuid>,
    pub parent_b: Option<Uuid>,
    pub wealth_share: i64,
    /// The character of the game that is them, once they have a body there.
    pub npc_id: Option<Uuid>,
}

pub async fn list_notables(pool: &PgPool, village: Option<Uuid>, alive_only: bool, limit: i64) -> Result<Vec<NotableRow>> {
    Ok(sqlx::query_as(
        "SELECT n.id, n.village_id, n.born_years, n.died_years, n.appearance_uuid, n.traits, n.parent_a, n.parent_b, n.wealth_share, e.npc_id
         FROM notables n LEFT JOIN population_embodiments e ON e.notable_id = n.id AND e.state = 'embodied'
         WHERE ($1::UUID IS NULL OR n.village_id = $1) AND (NOT $2 OR n.died_years IS NULL) ORDER BY n.born_years LIMIT $3",
    )
    .bind(village)
    .bind(alive_only)
    .bind(limit.clamp(1, 5000))
    .fetch_all(pool)
    .await?)
}

// ── Presence and public facts ────────────────────────────────────────────────

/// Replaces the presence list: a village not listed has no player any more.
pub async fn set_presence(pool: &PgPool, villages: &[(Uuid, i32)]) -> Result<usize> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM village_presence").execute(&mut *tx).await?;
    let mut saved = 0;
    for (village, players) in villages {
        // An unknown village id is skipped, not an error: the game may know a village the simulator does not.
        saved += sqlx::query("INSERT INTO village_presence (village_id, players) SELECT id, $2 FROM villages WHERE id = $1 ON CONFLICT (village_id) DO UPDATE SET players = $2, seen_at = now()")
            .bind(village)
            .bind(*players)
            .execute(&mut *tx)
            .await?
            .rows_affected() as usize;
    }
    tx.commit().await?;
    Ok(saved)
}

/// The most citizens of one village the transfers may spare: beyond, nobody would ever leave.
pub const MAX_KEPT: usize = 200;

/// Replaces who the transfers spare, in every village. `(village, citizen)`; an unknown village is skipped.
pub async fn set_kept(pool: &PgPool, kept: &[(Uuid, i64)]) -> Result<usize> {
    let (villages, citizens): (Vec<Uuid>, Vec<i64>) = kept.iter().copied().unzip();
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM village_kept").execute(&mut *tx).await?;
    let saved = sqlx::query(
        "INSERT INTO village_kept (village_id, citizen)
         SELECT k.village, k.citizen FROM UNNEST($1::uuid[], $2::bigint[]) AS k(village, citizen) JOIN villages v ON v.id = k.village
         ON CONFLICT DO NOTHING",
    )
    .bind(villages)
    .bind(citizens)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(saved as usize)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VillageFacts {
    pub village_id: Uuid,
    pub children: i64,
    pub adults: i64,
    pub elders: i64,
    pub total: i64,
    pub notables: i64,
    /// The background citizens to draw (`crowd_size`): citizens `0..crowd`, each from `identity_seed` and its number.
    pub crowd: i64,
    /// The most citizens a client draws (`crowd_draw_cap` of the village's settings): the budget of a display.
    pub draw_cap: i64,
    /// Shares of the statuses among those at the village's production; the rest are itinerant workers.
    pub statuses: Statuses,
    /// Who heads a company of the power and lives here, in the order of their tickers (`companies`).
    pub heads: Vec<CompanyHead>,
    /// The offices of the village that citizens hold, in the order of the power's world file.
    pub officers: Vec<Officer>,
    /// Its work lacks goods: those paid by the task feel it.
    pub work_is_short: bool,
    /// Real days an itinerant worker stays at most (0 = no transfers), and the citizens who are not transferred.
    pub transfer_days: f64,
    pub kept: Vec<i64>,
    /// Hour of the village's day the itinerant workers are in by (0 = no curfew).
    pub curfew_hour: f64,
    /// Hours the village's day is moved on by (0 but in a test).
    pub hour_shift: f64,
    pub events: VillageEvents,
    /// Which step of the simulation these figures belong to (0 while the engine is off): two machines with the
    /// same revision hold the same figures, whatever the moment they asked.
    pub revision: i64,
    /// Seed of the identities: the game draws the same crowd from it on every machine (`CrowdPlan.seed_of`).
    pub identity_seed: String,
    pub players_present: i32,
    /// False while the engine is off: the figures are then the world file's population, not a living one.
    pub live: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CompanyHead {
    pub corporation_id: Uuid,
    pub name: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Officer {
    /// The village's political entity in `social`.
    pub entity_id: Uuid,
    pub name: String,
    pub title: String,
}

/// Below that share of its work, a village's people talk of it.
const SHORT_WORK: f64 = 0.7;

/// What the village lives through right now (`population::events`).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct VillageEvents {
    /// From and to, unix seconds; told two hours ahead.
    pub inspection: Option<[i64; 2]>,
    pub convoy: Option<Convoy>,
}

/// The last convoy of refugees, or the next one from two days before it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Convoy {
    /// Unix seconds; the game has it pass at a fixed hour of the village's day this is in.
    pub at: i64,
    pub number: u64,
    /// The share of the production's posts whose people it changes (counted in `statuses.refugee`).
    pub share: f64,
    /// The village talks of it until then (unix seconds).
    pub until: i64,
}

/// What people planned for a village, as its crowd lives it.
fn planned_for(events: &[super::planned::PlannedEvent]) -> crate::population::events::Planned {
    use crate::events::{convoys, inspections};
    let of = |kind: &str| events.iter().filter(|e| e.kind == kind).map(|e| e.starts_at.unix_timestamp() as f64 / 3600.0).collect();
    crate::population::events::Planned { inspections: of(inspections::ID), convoys: of(convoys::ID) }
}

fn unix_s(hours: f64) -> i64 {
    (hours * 3600.0).round() as i64
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Statuses {
    pub refugee: f64,
    pub worker: f64,
    pub foreman: f64,
}

/// Nobody when no convoy ever comes.
fn convoy_share(s: &crate::population::Settings) -> f64 {
    if s.get("event_convoy_every_days") > 0.0 { s.get("event_convoy_share").clamp(0.0, 1.0) } else { 0.0 }
}

impl Statuses {
    /// Never negative, never more than everybody.
    fn of(s: &crate::population::Settings) -> Self {
        let share = |k: &str| s.get(k).clamp(0.0, 1.0);
        let (refugee, worker, foreman) = ((share("status_refugee_share") + convoy_share(s)).min(1.0), share("status_worker_share"), share("status_foreman_share"));
        let over = (refugee + worker + foreman).max(1.0);
        Self { refugee: refugee / over, worker: worker / over, foreman: foreman / over }
    }
}

/// What the crowd of a village is made of, in one consistent snapshot: the tick writes the cohorts and the clock
/// in one transaction and this reads them in one, so `revision` always belongs to the figures beside it.
pub async fn village_facts(pool: &PgPool, village: &crate::db::world::Village) -> Result<VillageFacts> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ").execute(&mut *tx).await?;
    let state: State = sqlx::query_as("SELECT enabled, seed, years, last_step_at FROM population_state WHERE id").fetch_one(&mut *tx).await?;
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT stage, count FROM population_cohorts WHERE village_id = $1").bind(village.id).fetch_all(&mut *tx).await?;
    let notables: i64 = sqlx::query_scalar("SELECT count(*) FROM notables WHERE village_id = $1 AND died_years IS NULL").bind(village.id).fetch_one(&mut *tx).await?;
    let players: Option<i32> = sqlx::query_scalar("SELECT players FROM village_presence WHERE village_id = $1 AND seen_at > now() - interval '5 minutes'").bind(village.id).fetch_optional(&mut *tx).await?;
    let heads: Vec<CompanyHead> = sqlx::query_as("SELECT corporation_id, name, head_title AS title FROM companies WHERE seat_village_id = $1 AND head_title IS NOT NULL ORDER BY ticker").bind(village.id).fetch_all(&mut *tx).await?;
    let kept: Vec<i64> = sqlx::query_scalar("SELECT citizen FROM village_kept WHERE village_id = $1 ORDER BY citizen").bind(village.id).fetch_all(&mut *tx).await?;
    let offices: Vec<String> = sqlx::query_scalar::<_, Vec<String>>("SELECT citizen_offices FROM federations WHERE id = $1").bind(village.federation_id).fetch_one(&mut *tx).await?;
    let activity: Option<f64> = sqlx::query_scalar("SELECT activity FROM village_funds WHERE village_id = $1").bind(village.id).fetch_optional(&mut *tx).await?;
    let planned = planned_for(&super::planned::of_village(&mut *tx, village.id).await?);
    tx.commit().await?;
    let (live, c) = if rows.is_empty() {
        (false, Cohorts::initial(village.population, &crate::population::Settings::default()))
    } else {
        let mut c = Cohorts::default();
        for (stage, count) in rows {
            match stage.as_str() {
                "child" => c.child = count,
                "adult" => c.adult = count,
                "elder" => c.elder = count,
                _ => {}
            }
        }
        (state.enabled, c)
    };
    // Not live: nothing moves, so the revision is always 0.
    let revision = if live { (state.years * 1_000_000.0).round() as i64 } else { 0 };
    let settings = load_settings(pool).await?.for_village(village.id, village.village_type.as_deref());
    let now_h = time::OffsetDateTime::now_utc().unix_timestamp() as f64 / 3600.0;
    let events = crate::population::events::at(state.seed, village.id.as_u128(), now_h, &settings, &planned);
    Ok(VillageFacts {
        village_id: village.id,
        children: c.child,
        adults: c.adult,
        elders: c.elder,
        total: c.total(),
        notables,
        crowd: crowd_size(c.total(), notables),
        draw_cap: settings.get("crowd_draw_cap").round().max(0.0) as i64,
        statuses: Statuses::of(&settings),
        heads,
        officers: offices.into_iter().map(|title| Officer { entity_id: village.political_entity_id, name: village.name.clone(), title }).collect(),
        work_is_short: settings.get("crowd_economy") >= 1.0 && activity.is_some_and(|a| a < SHORT_WORK),
        transfer_days: settings.get("crowd_transfer_days").max(0.0),
        kept,
        curfew_hour: settings.get("crowd_curfew_hour").clamp(0.0, 24.0),
        hour_shift: settings.get("crowd_hour_shift").clamp(-24.0, 24.0),
        events: VillageEvents {
            inspection: events.inspection.map(|(from, to)| [from, to].map(unix_s)),
            convoy: events.convoy.map(|c| Convoy { at: unix_s(c.at), number: c.number, share: convoy_share(&settings), until: unix_s(c.until) }),
        },
        revision,
        identity_seed: format!("{}:{}", state.seed, village.id),
        players_present: players.unwrap_or(0),
        live,
    })
}

/// How many background citizens the game draws: the inhabitants that are not notables (those have a body of their
/// own), rounded down on a fixed grid (a hundredth of its power of ten: 100 in the tens of thousands, 10 in the
/// thousands) so the figure only moves when the village really changed. Two machines that read it a tick apart then
/// draw the same crowd; a citizen is numbered `0..crowd`, so when it does move only the tail comes or goes.
pub fn crowd_size(total: i64, notables: i64) -> i64 {
    let background = (total - notables).max(0);
    let mut decade = 1;
    while decade * 10 <= background {
        decade *= 10;
    }
    let step = (decade / 100).max(1);
    background / step * step
}

// ── Embodiments ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Embodiment {
    pub notable_id: Uuid,
    pub village_id: Uuid,
    pub post: Option<String>,
    pub appearance_uuid: Uuid,
    pub traits: serde_json::Value,
    pub born_years: f64,
    pub wealth_share: i64,
    pub state: String,
    pub npc_id: Option<Uuid>,
    pub arrival_village_id: Option<Uuid>,
}

/// Who should be embodied: the living holders of a post (the fixed characters of a village). The row of a
/// holder is created `requested` the first time it is asked for; one whose notable died is `released`.
pub async fn embodiments(pool: &PgPool, village: Option<Uuid>) -> Result<Vec<Embodiment>> {
    sqlx::query(
        "INSERT INTO population_embodiments (notable_id)
         SELECT p.holder FROM village_posts p JOIN notables n ON n.id = p.holder AND n.died_years IS NULL
         WHERE p.holder IS NOT NULL ON CONFLICT (notable_id) DO NOTHING",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE population_embodiments e SET state = 'released', updated_at = now()
         FROM notables n WHERE n.id = e.notable_id AND n.died_years IS NOT NULL AND e.state <> 'released'",
    )
    .execute(pool)
    .await?;
    Ok(sqlx::query_as(
        "SELECT e.notable_id, n.village_id, (SELECT p.post FROM village_posts p WHERE p.holder = n.id ORDER BY p.post LIMIT 1) AS post,
                n.appearance_uuid, n.traits, n.born_years, n.wealth_share, e.state, e.npc_id, e.arrival_village_id
         FROM population_embodiments e JOIN notables n ON n.id = e.notable_id
         WHERE $1::UUID IS NULL OR n.village_id = $1 ORDER BY n.village_id, e.notable_id",
    )
    .bind(village)
    .fetch_all(pool)
    .await?)
}

/// Allowed moves: requested -> arriving -> embodied -> released, and released -> requested (again later).
pub fn embodiment_move_allowed(from: &str, to: &str) -> bool {
    from == to || matches!((from, to), ("requested", "arriving") | ("arriving", "embodied") | ("embodied", "released") | ("arriving", "released") | ("requested", "released") | ("released", "requested"))
}

pub async fn set_embodiment(pool: &PgPool, notable: Uuid, to: &str, npc: Option<Uuid>, arrival_village: Option<Uuid>) -> Result<Option<Embodiment>> {
    let Some(from): Option<String> = sqlx::query_scalar("SELECT state FROM population_embodiments WHERE notable_id = $1").bind(notable).fetch_optional(pool).await? else {
        return Ok(None);
    };
    if !embodiment_move_allowed(&from, to) {
        return Err(crate::error::AppError::conflict("EMBODIMENT_STATE", format!("{from} -> {to} is not allowed")));
    }
    sqlx::query(
        "UPDATE population_embodiments SET state = $2, npc_id = CASE WHEN $2 = 'released' THEN NULL ELSE COALESCE($3, npc_id) END,
            arrival_village_id = COALESCE($4, arrival_village_id), updated_at = now() WHERE notable_id = $1",
    )
    .bind(notable)
    .bind(to)
    .bind(npc)
    .bind(arrival_village)
    .execute(pool)
    .await?;
    // The notable takes the face of the NPC that embodies it: the game draws an NPC's look from its own id
    // (`CharacterAppearance.from_uuid`) and the crowd draws a notable's from `appearance_uuid`, so the one
    // becomes the other at the first embodiment (nobody saw the notable before, as for its name).
    if to == "embodied" {
        sqlx::query("UPDATE notables n SET appearance_uuid = e.npc_id FROM population_embodiments e WHERE e.notable_id = n.id AND n.id = $1 AND e.npc_id IS NOT NULL")
            .bind(notable)
            .execute(pool)
            .await?;
    }
    Ok(embodiments(pool, None).await?.into_iter().find(|e| e.notable_id == notable))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PostRow {
    pub village_id: Uuid,
    pub post: String,
    pub holder: Option<Uuid>,
    pub vacant_since_years: Option<f64>,
}

pub async fn list_posts(pool: &PgPool, village: Option<Uuid>) -> Result<Vec<PostRow>> {
    Ok(sqlx::query_as("SELECT village_id, post, holder, vacant_since_years FROM village_posts WHERE ($1::UUID IS NULL OR village_id = $1) ORDER BY village_id, post")
        .bind(village)
        .fetch_all(pool)
        .await?)
}

/// `(village, born_years, died_years)` of a notable.
pub async fn notable_facts(pool: &PgPool, notable: Uuid) -> Result<Option<(Uuid, f64, Option<f64>)>> {
    Ok(sqlx::query_as("SELECT village_id, born_years, died_years FROM notables WHERE id = $1").bind(notable).fetch_optional(pool).await?)
}

/// Names a holder (`Some`) or leaves the post vacant since `years` (`None`: the village's rule fills it after the delay).
pub async fn set_post_holder(pool: &PgPool, village: Uuid, post: &str, holder: Option<Uuid>, years: f64) -> Result<()> {
    upsert_posts(&mut *pool.acquire().await?, village, &[(post, holder, if holder.is_some() { None } else { Some(years) })]).await
}

/// `(post, holder, vacant since)` of each post written.
async fn upsert_posts(db: &mut sqlx::PgConnection, village: Uuid, posts: &[(&str, Option<Uuid>, Option<f64>)]) -> Result<()> {
    if posts.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO village_posts (village_id, post, holder, vacant_since_years)
         SELECT $1, post, holder, vacant FROM UNNEST($2::TEXT[], $3::UUID[], $4::DOUBLE PRECISION[]) AS t(post, holder, vacant)
         ON CONFLICT (village_id, post) DO UPDATE SET holder = EXCLUDED.holder, vacant_since_years = EXCLUDED.vacant_since_years",
    )
    .bind(village)
    .bind(posts.iter().map(|p| p.0.to_string()).collect::<Vec<_>>())
    .bind(posts.iter().map(|p| p.1).collect::<Vec<_>>())
    .bind(posts.iter().map(|p| p.2).collect::<Vec<_>>())
    .execute(db)
    .await?;
    Ok(())
}
/// Gives a village that many inhabitants without starting it over: its cohorts, once founded, keep
/// their shares (what rounding leaves goes to the adults). Notables, posts and funds are untouched.
pub async fn set_population(pool: &PgPool, village: Uuid, population: i64) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE villages SET population = $2, updated_at = now() WHERE id = $1").bind(village).bind(population).execute(&mut *tx).await?;
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT stage, count FROM population_cohorts WHERE village_id = $1 FOR UPDATE").bind(village).fetch_all(&mut *tx).await?;
    let total: i64 = rows.iter().map(|(_, n)| n).sum();
    if !rows.is_empty() {
        let mut left = population;
        for (stage, count) in rows.iter().filter(|(stage, _)| stage != "adult") {
            let share = if total > 0 { (i128::from(*count) * i128::from(population) / i128::from(total)) as i64 } else { 0 };
            left -= share;
            sqlx::query("UPDATE population_cohorts SET count = $3 WHERE village_id = $1 AND stage = $2").bind(village).bind(stage).bind(share).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO population_cohorts (village_id, stage, count) VALUES ($1, 'adult', $2) ON CONFLICT (village_id, stage) DO UPDATE SET count = $2")
            .bind(village).bind(left).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Starts the population over (a test tier): the cohorts, the notables with their funds, posts, transfers and
/// embodiments are emptied, and with `per_village` the villages get that many inhabitants, from which the engine
/// founds its cohorts at the next tick. With `village` only that village starts over (its tier alone); without,
/// all of them do and the clock goes back to zero. The history and the settings stay.
pub async fn reset(pool: &PgPool, per_village: Option<i64>, village: Option<Uuid>) -> Result<()> {
    let mut tx = pool.begin().await?;
    match village {
        None => {
            sqlx::query("TRUNCATE notables, village_funds, fund_transfers, village_posts, population_embodiments, population_cohorts CASCADE").execute(&mut *tx).await?;
            sqlx::query("UPDATE population_state SET years = 0, last_step_at = NULL").execute(&mut *tx).await?;
        }
        Some(v) => {
            // Its notables go with their posts and embodiments (foreign keys); its fund and cohorts by hand.
            for table in ["village_posts", "village_funds", "population_cohorts", "notables"] {
                sqlx::query(&format!("DELETE FROM {table} WHERE village_id = $1")).bind(v).execute(&mut *tx).await?;
            }
        }
    }
    if let Some(n) = per_village {
        sqlx::query("UPDATE villages SET population = $1 WHERE $2::UUID IS NULL OR id = $2").bind(n).bind(village).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::crowd_size;

    #[test]
    fn the_crowd_leaves_out_the_notables_and_moves_on_a_fixed_grid() {
        assert_eq!(crowd_size(250, 10), 240, "small: every citizen counts");
        assert_eq!(crowd_size(5, 10), 0, "never negative");
        // Tens of thousands: a grid of 100, the same whatever the exact figure.
        assert_eq!((crowd_size(20_000, 0), crowd_size(20_099, 0), crowd_size(20_100, 0)), (20_000, 20_000, 20_100));
        assert_eq!(crowd_size(65_000, 0), 65_000);
        assert_eq!(crowd_size(7_676_150, 0), 7_670_000, "millions: a grid of 10 000");
    }
}
