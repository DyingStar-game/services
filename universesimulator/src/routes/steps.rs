//! What a mission written by hand asks for (ADR 0032), step after step: the kinds of objectives the game already plays
//! for the simulator's own missions. A new kind is a variant of [`Step`], its objective here, and its form in the panel.

use serde_json::{json, Value};
use uuid::Uuid;

use super::reads::federation;
use crate::db::{catalog::{self, Federation, Resource}, world::{self, Village, Warehouse}, written::{Step, Take}};
use crate::error::{AppError, Result};
use crate::simulation::{publisher::{free_at, location, quantity_text, village_poi, warehouse_poi}, stocks};
use crate::state::AppState;

pub const MOST_STEPS: usize = 5;
/// What one step may ask to carry, in the unit of the good.
const MOST_GOODS: i64 = 100_000;

/// The trade it is: one that carries goods is the haulers'.
pub fn category(steps: &[Step]) -> &'static str {
    if steps.iter().any(Step::carries) { "delivery" } else { "exploration" }
}

async fn place(st: &AppState, id: Uuid) -> Result<(Village, Federation)> {
    let village = world::get_village(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("village {id}")))?;
    let fed = federation(st, Some(village.federation_id)).await?;
    Ok((village, fed))
}

async fn good(st: &AppState, id: Uuid, quantity: i64) -> Result<Resource> {
    if !(1..=MOST_GOODS).contains(&quantity) {
        return Err(AppError::BadRequest(format!("a step carries 1 to {MOST_GOODS}")));
    }
    catalog::get_resource(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("resource {id}")))
}

/// Where a village receives goods.
async fn receiving(st: &AppState, village: &Village) -> Result<Warehouse> {
    let id = village.main_warehouse_id.ok_or_else(|| AppError::conflict("NO_WAREHOUSE", format!("{} has no warehouse", village.name)))?;
    world::get_warehouse(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("warehouse {id}")))
}

/// The warehouse of a village with the most of a good that no mission counts on, [takes] of this one included.
async fn giving(st: &AppState, village: &Village, good: &Resource, quantity: i64, takes: &[Take]) -> Result<Warehouse> {
    let mut best: Option<(i64, Warehouse)> = None;
    for w in stocks::village_warehouses(st, village.id, village.main_warehouse_id).await? {
        let taken: i64 = takes.iter().filter(|t| t.warehouse_id == w.id && t.resource_id == good.id).map(|t| t.quantity).sum();
        let free = free_at(st, w.id, Uuid::nil(), good).await? - taken;
        if best.as_ref().is_none_or(|(b, _)| free > *b) {
            best = Some((free, w));
        }
    }
    let (free, warehouse) = best.ok_or_else(|| AppError::conflict("NO_WAREHOUSE", format!("{} has no warehouse", village.name)))?;
    if free < quantity {
        let left = quantity_text(free.max(0), &good.unit);
        return Err(AppError::conflict("INSUFFICIENT_STOCK", format!("{} has {left} of {} to give", village.name, good.name)));
    }
    Ok(warehouse)
}

/// The objectives of the steps as the mission service takes them, and the goods they count on.
pub async fn objectives(st: &AppState, steps: &[Step], issuer: &Value) -> Result<(Vec<Value>, Vec<Take>)> {
    if !(1..=MOST_STEPS).contains(&steps.len()) {
        return Err(AppError::BadRequest(format!("a mission has 1 to {MOST_STEPS} steps")));
    }
    let (mut objectives, mut takes) = (vec![], vec![]);
    for (i, step) in steps.iter().enumerate() {
        let (to, fed) = place(st, step.village()).await?;
        let mut objective = match step {
            Step::Visit { .. } => {
                let poi = village_poi(st, &fed, to.id).await?.ok_or_else(|| AppError::conflict("VILLAGE_NOT_PLACED", "the game does not know where this village is"))?;
                json!({
                    "type": "visit",
                    "titleI18n": { "en": format!("Go to {}", to.name), "fr": format!("Allez à {}", to.name) },
                    "locationTo": { "name": to.name, "scene": fed.planet_internal_name, "village": to.name, "villageId": to.id, "poiUuid": poi },
                    "params": { "zone": { "kind": "poi", "poiId": poi } },
                })
            }
            Step::Deliver { resource_id, quantity, .. } => {
                let good = good(st, *resource_id, *quantity).await?;
                let shelf = receiving(st, &to).await?;
                let (qty, fr) = (quantity_text(*quantity, &good.unit), good.name_fr.as_ref().unwrap_or(&good.name));
                json!({
                    "type": "deliver_material",
                    "titleI18n": {
                        "en": format!("Bring {qty} of {} to the warehouse of {}", good.name, to.name),
                        "fr": format!("Apportez {qty} — {fr} à l'entrepôt de {}", to.name),
                    },
                    "targetQuantity": quantity,
                    "unit": good.unit,
                    "locationTo": location(&shelf, &to.name),
                    "params": { "goodType": good.inventory_good_type, "zone": { "kind": "poi", "poiId": warehouse_poi(st, &fed, &shelf).await? }, "via": "warehouse" },
                })
            }
            Step::Transport { from_village_id, resource_id, quantity, .. } => {
                if *from_village_id == to.id {
                    return Err(AppError::BadRequest("a transport goes from one village to another".into()));
                }
                let good = good(st, *resource_id, *quantity).await?;
                let (from, from_fed) = place(st, *from_village_id).await?;
                let source = giving(st, &from, &good, *quantity, &takes).await?;
                let shelf = receiving(st, &to).await?;
                takes.push(Take { step: i as i32, warehouse_id: source.id, resource_id: good.id, quantity: *quantity });
                let (qty, fr) = (quantity_text(*quantity, &good.unit), good.name_fr.as_ref().unwrap_or(&good.name));
                json!({
                    "type": "transport",
                    "titleI18n": {
                        "en": format!("Deliver {qty} of {} from {} to {}", good.name, from.name, to.name),
                        "fr": format!("Livrez {qty} — {fr} de {} à {}", from.name, to.name),
                    },
                    "targetQuantity": quantity,
                    "unit": good.unit,
                    "locationFrom": location(&source, &from.name),
                    "locationTo": location(&shelf, &to.name),
                    "params": {
                        "goodType": good.inventory_good_type,
                        "source": { "kind": "poi", "poiId": warehouse_poi(st, &from_fed, &source).await? },
                        "zone": { "kind": "poi", "poiId": warehouse_poi(st, &fed, &shelf).await? },
                        "via": "warehouse",
                    },
                })
            }
        };
        objective["title"] = objective["titleI18n"]["en"].clone();
        objective["order"] = json!(i);
        objective["payload"] = json!({ "source": "universesimulator", "issuer": issuer });
        objectives.push(objective);
    }
    Ok((objectives, takes))
}
