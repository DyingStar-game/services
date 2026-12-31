//! Who may offer a mission (ADR 0032): the powers and the companies of the world, never a player nor their corporation.

use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Issuer {
    pub id: Uuid,
    pub name: String,
    /// As the mission service says it: `politics` or `corporation`.
    #[serde(rename = "type")]
    pub issuer_type: String,
    /// What it is for people: `power`, `village` or `company`.
    pub nature: String,
    #[serde(skip)]
    pub federation_id: Uuid,
}

/// A company named as its power is the same one for players: the power stands for both.
const ISSUERS: &str = "SELECT * FROM (
        SELECT political_entity_id AS id, name, 'politics' AS issuer_type, 'power' AS nature, id AS federation_id FROM federations
        UNION ALL
        SELECT political_entity_id, name, 'politics', 'village', federation_id FROM villages WHERE active
        UNION ALL
        SELECT c.corporation_id, c.name, 'corporation', 'company', c.federation_id FROM companies c
            JOIN federations f ON f.id = c.federation_id WHERE c.name <> f.name
    ) i";

/// The powers first, then the companies, then the villages.
pub async fn list(pool: &PgPool) -> Result<Vec<Issuer>> {
    Ok(sqlx::query_as(&format!("{ISSUERS} ORDER BY array_position(ARRAY['power', 'company', 'village'], nature), name")).fetch_all(pool).await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Issuer>> {
    Ok(sqlx::query_as(&format!("{ISSUERS} WHERE id = $1")).bind(id).fetch_optional(pool).await?)
}
