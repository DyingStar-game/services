//! What players did beside their missions: one shape, a source for each kind (ADR 0030).

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Doing {
    /// `sale`, `delivery`, `damage` or `repair`.
    pub kind: String,
    /// Unique among its kind.
    pub id: String,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub player_id: Option<Uuid>,
    pub village_id: Uuid,
    /// The good sold or delivered.
    pub resource_id: Option<Uuid>,
    /// What was brought, and what of it was taken.
    pub quantity: Option<i64>,
    pub accepted: Option<i64>,
    /// Paid to the player; owed by them, for a damage.
    pub amount: Option<i64>,
    /// What was damaged or repaired.
    pub object_id: Option<Uuid>,
    pub object_kind: Option<String>,
    pub health: Option<f32>,
    /// From the planet's centre.
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    /// Nothing is left to do about it: paid, taken in, or repaired.
    pub settled: bool,
}

#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub federation: Uuid,
    pub village: Option<Uuid>,
    pub player: Option<Uuid>,
    pub kind: Option<&'a str>,
    /// Older than this: the next page.
    pub before: Option<OffsetDateTime>,
    pub limit: i64,
}

/// A source: its columns in the order of [Doing], its table joined to its village `v`, its player and its instant.
struct Source {
    kind: &'static str,
    cols: &'static str,
    from: &'static str,
    player: &'static str,
    at: &'static str,
}

const OF_A_REPORT: &str = "damage_reports d JOIN villages v ON v.id = d.village_id";

const SOURCES: [Source; 4] = [
    Source {
        kind: "sale",
        cols: "s.idempotency_key, s.created_at, s.player_id, v.id, s.resource_id, s.quantity, s.bought, s.amount,
               NULL::UUID, NULL::TEXT, NULL::REAL, NULL::FLOAT8, NULL::FLOAT8, NULL::FLOAT8, s.paid_at IS NOT NULL",
        from: "warehouse_sales s JOIN warehouses w ON w.id = s.warehouse_id JOIN villages v ON v.id = w.village_id",
        player: "s.player_id",
        at: "s.created_at",
    },
    Source {
        kind: "delivery",
        cols: "l.id::TEXT, l.created_at, l.deliverer_id, v.id, l.resource_id, l.requested_quantity, l.accepted_quantity, NULL::BIGINT,
               NULL::UUID, NULL::TEXT, NULL::REAL, NULL::FLOAT8, NULL::FLOAT8, NULL::FLOAT8, l.status = 'done'",
        from: "warehouse_deliveries l JOIN warehouses w ON w.id = l.warehouse_id AND l.deliverer_type = 'player'
               JOIN villages v ON v.id = w.village_id",
        player: "l.deliverer_id",
        at: "l.created_at",
    },
    Source {
        kind: "damage",
        cols: "d.id::TEXT, d.reported_at, d.culprit_id, v.id, NULL::UUID, NULL::BIGINT, NULL::BIGINT, d.fine_planned,
               d.object_id, d.kind, d.health, d.x, d.y, d.z, d.closed_at IS NOT NULL",
        from: OF_A_REPORT,
        player: "d.culprit_id",
        at: "d.reported_at",
    },
    Source {
        kind: "repair",
        cols: "d.id::TEXT, d.closed_at, d.repaired_by, v.id, NULL::UUID, NULL::BIGINT, NULL::BIGINT, NULL::BIGINT,
               d.object_id, d.kind, NULL::REAL, d.x, d.y, d.z, true",
        from: "damage_reports d JOIN villages v ON v.id = d.village_id AND d.closed_as = 'repaired' AND d.repaired_by IS NOT NULL",
        player: "d.repaired_by",
        at: "d.closed_at",
    },
];

pub fn is_kind(kind: &str) -> bool {
    SOURCES.iter().any(|s| s.kind == kind)
}

/// The latest first. Each source gives at most a page, whatever it holds.
pub async fn list(pool: &PgPool, f: &Filter<'_>) -> Result<Vec<Doing>> {
    let parts: Vec<String> = SOURCES
        .iter()
        .filter(|s| f.kind.is_none_or(|k| k == s.kind))
        .map(|Source { kind, cols, from, player, at }| {
            format!(
                "(SELECT '{kind}', {cols} FROM {from}
                  WHERE v.federation_id = $1 AND ($2::UUID IS NULL OR v.id = $2) AND ($3::UUID IS NULL OR {player} = $3)
                    AND ($4::TIMESTAMPTZ IS NULL OR {at} < $4)
                  ORDER BY {at} DESC LIMIT $5)"
            )
        })
        .collect();
    let sql = format!(
        "SELECT * FROM ({}) AS doings (kind, id, at, player_id, village_id, resource_id, quantity, accepted, amount,
             object_id, object_kind, health, x, y, z, settled)
         ORDER BY at DESC, id LIMIT $5",
        parts.join(" UNION ALL ")
    );
    Ok(sqlx::query_as(&sql).bind(f.federation).bind(f.village).bind(f.player).bind(f.before).bind(f.limit).fetch_all(pool).await?)
}
