//! What the operator of a client sees and changes of how its NPCs live, beside
//! the owner's API (`client::api`): shift patterns, the warehouse of each
//! village, manual tasks, each NPC's recent log lines. The cluster client
//! serves it to the admin panel (its BFF, a token, in the cluster only); a
//! player's client serves it to its own studio. The gateway is not involved:
//! all of it is the client's own data.
//!
//! Same routes and shapes as the service had before the clients played the
//! NPCs (`/api/admin/schedule/…`, `/api/admin/villages`, tasks, logs), without
//! the `/admin` prefix. Who changes something is said by the `X-Npc-Actor`
//! header (the BFF puts the admin's name there), and logged.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use time::OffsetDateTime;
use tracing::{info, Level};
use uuid::Uuid;

use super::{
    brain::Shared,
    overrides,
    store::{Assignment, Store, Task},
    tasks, ClientConfig,
};
use crate::{
    error::{NpcError, Result},
    schedule::{validate_pattern, RawPattern, Schedule, ScheduleFile, ACTIVITY_KEYS},
    world_data::{poi::VillageKind, WorldData},
};

/// Where the edited shift patterns are kept (`content` of the store).
const KIND: &str = "schedules";
const NAME: &str = "schedules";
/// Who changes something, as the admin panel's BFF says it.
pub(crate) const ACTOR: &str = "x-npc-actor";

#[derive(Clone)]
pub struct Operator {
    pub cfg: Arc<ClientConfig>,
    pub shared: Arc<Shared>,
}

pub fn routes() -> Router<Operator> {
    Router::new()
        .route("/api/schedule/patterns", get(patterns).post(create_pattern))
        .route("/api/schedule/patterns/{name}", get(pattern).put(update_pattern).delete(delete_pattern))
        .route("/api/schedule/import", post(import))
        .route("/api/schedule/activity-actions", get(activity_actions).put(set_activity_actions))
        .route("/api/schedule/legend", get(legend))
        .route("/api/villages", get(villages))
        .route("/api/villages/{code}/workplace", put(set_workplace).delete(delete_workplace))
        .route("/api/task-kinds", get(|| async { Json(tasks::kinds()) }))
        .route("/api/npcs/{id}/tasks", get(list_tasks).post(create_task))
        .route("/api/npcs/{id}/tasks/{task_id}", delete(cancel_task))
        .route("/api/npcs/{id}/logs", get(logs))
        .route("/api/npcs/{id}/config", get(config).patch(patch_config))
        .route("/api/npcs/{id}/reassign", post(reassign))
}

pub(super) fn actor(h: &HeaderMap) -> Option<String> {
    h.get(ACTOR).and_then(|v| v.to_str().ok()).map(|v| v.chars().take(128).collect())
}

/// One of the token's NPCs, or 404.
fn mine(op: &Operator, id: Uuid) -> Result<()> {
    let roster = op.shared.board.roster.lock().unwrap();
    roster
        .0
        .iter()
        .any(|n| n.id == id)
        .then_some(())
        .ok_or_else(|| NpcError::NotFound(format!("NPC {id} of this client")))
}

// ─── Shift patterns ──────────────────────────────────────────────────────────

/// When and by whom a pattern was last changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    /// `import` (from a file) or `panel`.
    source: String,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    updated_by: Option<String>,
}

/// The patterns as kept: the schedules file, and who changed each pattern.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Doc {
    #[serde(flatten)]
    file: ScheduleFile,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    meta: BTreeMap<String, Meta>,
}

/// The shift patterns as edited since the client was installed, if they were.
pub async fn kept_schedule(store: &Store) -> Result<Option<ScheduleFile>> {
    Ok(kept(store).await?.map(|d| d.file))
}

async fn kept(store: &Store) -> Result<Option<Doc>> {
    let Some(yaml) = store.version(KIND, NAME, None).await?.and_then(|v| v.yaml) else { return Ok(None) };
    serde_yaml::from_str(&yaml).map(Some).map_err(|e| NpcError::Config(format!("kept schedules: {e}")))
}

/// The patterns in force: as kept, else the file the client was started with.
async fn doc(op: &Operator) -> Result<Doc> {
    doc_of(&op.shared.store, &op.cfg.schedules).await
}

async fn doc_of(store: &Store, schedules: &std::path::Path) -> Result<Doc> {
    if let Some(d) = kept(store).await? {
        return Ok(d);
    }
    let file = match std::fs::read_to_string(schedules) {
        Ok(text) => {
            serde_yaml::from_str(&text).map_err(|e| NpcError::Config(format!("{}: {e}", schedules.display())))?
        }
        Err(_) => ScheduleFile::default(),
    };
    let at = std::fs::metadata(schedules)
        .and_then(|m| m.modified())
        .map(OffsetDateTime::from)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let meta = file
        .schedules
        .keys()
        .map(|n| (n.clone(), Meta { source: "import".into(), updated_at: at, updated_by: None }))
        .collect();
    Ok(Doc { file, meta })
}

/// A pattern the admin panel had set on the service: name, description, days, by whom.
pub(crate) type FormerPattern = (String, Option<String>, Vec<String>, Option<String>);

/// The shift patterns and activity → actions rows the admin panel had set on the
/// service of `develop`, kept over the file's (`legacy`). Its letters are this
/// client's: at work (`T`, and `t`, a handover) or off (the rest: meals and
/// mandatory activities are not in the game). Returns how many patterns.
pub(crate) async fn take_over_patterns(
    store: &Store,
    schedules: &std::path::Path,
    patterns: &[FormerPattern],
    activity_actions: &[(String, Vec<String>)],
) -> Result<usize> {
    if patterns.is_empty() && activity_actions.is_empty() {
        return Ok(0);
    }
    let mut d = doc_of(store, schedules).await?;
    for (name, description, days, by) in patterns {
        let days: Vec<String> = days
            .iter()
            .map(|row| row.chars().map(|c| if matches!(c, 'T' | 't') { 'T' } else { '.' }).collect())
            .collect();
        if let Err(e) = crate::schedule::validate_pattern(name, &days) {
            tracing::warn!(pattern = %name, error = %e, "former pattern not taken over");
            continue;
        }
        d.file.schedules.insert(name.clone(), RawPattern { days, description: description.clone() });
        touched(&mut d, name, "panel", by.clone());
    }
    let known = |a: &String| crate::actions::registry::known(a);
    for (activity, actions) in activity_actions {
        let actions: Vec<String> = actions.iter().filter(|a| known(a)).cloned().collect();
        match activity.as_str() {
            "always" => d.file.always_allowed = Some(actions),
            "work" | "transmission" | "off" => {
                let key = if activity == "off" { "off" } else { "work" };
                let map = d.file.activity_actions.get_or_insert_with(Default::default);
                // A handover was work: its actions join work's, never replace them.
                let slot = map.entry(key.to_string()).or_default();
                for a in actions {
                    if !slot.contains(&a) {
                        slot.push(a);
                    }
                }
            }
            _ => {}
        }
    }
    let yaml = serde_yaml::to_string(&d).map_err(|e| NpcError::Config(e.to_string()))?;
    store.save_version(KIND, NAME, Some(&yaml), Some("taken over from the service")).await?;
    Ok(patterns.len())
}

/// Keep `d`, and play it from now on: the NPCs pick it up at their next tick.
async fn keep(op: &Operator, d: &Doc, note: &str) -> Result<()> {
    let yaml = serde_yaml::to_string(d).map_err(|e| NpcError::Config(e.to_string()))?;
    op.shared.store.save_version(KIND, NAME, Some(&yaml), Some(note)).await?;
    *op.shared.schedule.write().unwrap() = Arc::new(Schedule::from_file(d.file.clone()));
    Ok(())
}

fn pattern_json(d: &Doc, name: &str) -> Option<Value> {
    let p = d.file.schedules.get(name)?;
    let m = d.meta.get(name);
    Some(json!({
        "name": name,
        "description": p.description,
        "days": p.days,
        "source": m.map_or("import", |m| m.source.as_str()),
        "updatedAt": m.map(|m| m.updated_at).unwrap_or(OffsetDateTime::UNIX_EPOCH)
            .format(&time::format_description::well_known::Rfc3339).unwrap_or_default(),
        "updatedBy": m.and_then(|m| m.updated_by.clone()),
    }))
}

fn touched(d: &mut Doc, name: &str, source: &str, by: Option<String>) {
    d.meta.insert(
        name.to_string(),
        Meta { source: source.into(), updated_at: OffsetDateTime::now_utc(), updated_by: by },
    );
}

pub(crate) async fn patterns(State(op): State<Operator>) -> Result<Json<Value>> {
    let d = doc(&op).await?;
    let items: Vec<Value> = d.file.schedules.keys().filter_map(|n| pattern_json(&d, n)).collect();
    Ok(Json(json!({ "items": items })))
}

pub(crate) async fn pattern(State(op): State<Operator>, Path(name): Path<String>) -> Result<Json<Value>> {
    let d = doc(&op).await?;
    let p = pattern_json(&d, &name).ok_or_else(|| NpcError::NotFound(format!("pattern '{name}'")))?;
    Ok(Json(json!({ "pattern": p })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PatternBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    days: Vec<String>,
}

pub(crate) async fn create_pattern(
    State(op): State<Operator>,
    headers: HeaderMap,
    Json(b): Json<PatternBody>,
) -> Result<(StatusCode, Json<Value>)> {
    let name = b.name.clone().ok_or_else(|| NpcError::BadRequest("name is required".into()))?;
    validate_pattern(&name, &b.days).map_err(NpcError::BadRequest)?;
    let mut d = doc(&op).await?;
    if d.file.schedules.contains_key(&name) {
        return Err(NpcError::Conflict(format!("pattern '{name}' already exists")));
    }
    let by = actor(&headers);
    d.file.schedules.insert(name.clone(), crate::schedule::RawPattern { days: b.days, description: b.description });
    touched(&mut d, &name, "panel", by.clone());
    keep(&op, &d, &format!("pattern {name} created")).await?;
    info!(pattern = %name, by = ?by, "shift pattern created");
    Ok((StatusCode::CREATED, Json(json!({ "pattern": pattern_json(&d, &name) }))))
}

pub(crate) async fn update_pattern(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(b): Json<PatternBody>,
) -> Result<Json<Value>> {
    validate_pattern(&name, &b.days).map_err(NpcError::BadRequest)?;
    let mut d = doc(&op).await?;
    if !d.file.schedules.contains_key(&name) {
        return Err(NpcError::NotFound(format!("pattern '{name}'")));
    }
    let by = actor(&headers);
    d.file.schedules.insert(name.clone(), crate::schedule::RawPattern { days: b.days, description: b.description });
    touched(&mut d, &name, "panel", by.clone());
    keep(&op, &d, &format!("pattern {name} edited")).await?;
    info!(pattern = %name, by = ?by, "shift pattern edited");
    Ok(Json(json!({ "pattern": pattern_json(&d, &name) })))
}

pub(crate) async fn delete_pattern(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<StatusCode> {
    let mut d = doc(&op).await?;
    if d.file.schedules.remove(&name).is_none() {
        return Err(NpcError::NotFound(format!("pattern '{name}'")));
    }
    d.meta.remove(&name);
    keep(&op, &d, &format!("pattern {name} deleted")).await?;
    info!(pattern = %name, by = ?actor(&headers), "shift pattern deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ImportMode {
    /// Only add what is missing: edits are kept.
    #[default]
    Missing,
    /// Replace the patterns and mapping rows the file has.
    Overwrite,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportBody {
    #[serde(default)]
    mode: ImportMode,
    /// YAML in the format of `config/schedules.yaml`; absent = that file.
    #[serde(default)]
    yaml: Option<String>,
}

#[derive(Debug, Default, Serialize)]
struct ImportReport {
    created: Vec<String>,
    updated: Vec<String>,
    skipped: Vec<String>,
    errors: Vec<String>,
}

pub(crate) async fn import(
    State(op): State<Operator>,
    headers: HeaderMap,
    Json(b): Json<ImportBody>,
) -> Result<Json<Value>> {
    let yaml = match b.yaml {
        Some(y) => y,
        None => std::fs::read_to_string(&op.cfg.schedules)?,
    };
    let file: ScheduleFile = serde_yaml::from_str(&yaml).map_err(|e| NpcError::BadRequest(e.to_string()))?;
    let by = actor(&headers);
    let mut d = doc(&op).await?;
    let mut report = ImportReport::default();
    for (name, raw) in file.schedules {
        if let Err(e) = validate_pattern(&name, &raw.days) {
            report.errors.push(e);
            continue;
        }
        let exists = d.file.schedules.contains_key(&name);
        if exists && b.mode == ImportMode::Missing {
            report.skipped.push(name);
            continue;
        }
        d.file.schedules.insert(name.clone(), raw);
        touched(&mut d, &name, "import", by.clone());
        if exists {
            report.updated.push(name)
        } else {
            report.created.push(name)
        }
    }
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    for (key, actions) in file.activity_actions.into_iter().flatten() {
        let key = key.to_lowercase();
        if ACTIVITY_KEYS.contains(&key.as_str()) && key != "always" {
            rows.push((key, actions));
        } else {
            report.errors.push(format!("activity_actions.{key}: unknown activity"));
        }
    }
    if let Some(always) = file.always_allowed {
        rows.push(("always".into(), always));
    }
    for (activity, actions) in rows {
        let label = format!("activity_actions.{activity}");
        let exists = if activity == "always" {
            d.file.always_allowed.is_some()
        } else {
            d.file.activity_actions.as_ref().is_some_and(|m| m.contains_key(&activity))
        };
        if exists && b.mode == ImportMode::Missing {
            report.skipped.push(label);
            continue;
        }
        set_row(&mut d.file, &activity, actions);
        if exists {
            report.updated.push(label)
        } else {
            report.created.push(label)
        }
    }
    if !report.created.is_empty() || !report.updated.is_empty() {
        keep(&op, &d, "schedules imported").await?;
    }
    info!(
        by = ?by,
        created = report.created.len(),
        updated = report.updated.len(),
        errors = report.errors.len(),
        "shift patterns imported"
    );
    Ok(Json(json!({ "report": report })))
}

fn set_row(file: &mut ScheduleFile, activity: &str, actions: Vec<String>) {
    if activity == "always" {
        file.always_allowed = Some(actions);
    } else {
        file.activity_actions.get_or_insert_with(BTreeMap::new).insert(activity.to_string(), actions);
    }
}

pub(crate) async fn activity_actions(State(op): State<Operator>) -> Json<Value> {
    Json(json!({ "items": op.shared.schedule().activity_actions() }))
}

/// Replace the actions of the activities given (the others unchanged).
pub(crate) async fn set_activity_actions(
    State(op): State<Operator>,
    headers: HeaderMap,
    Json(b): Json<BTreeMap<String, Vec<String>>>,
) -> Result<Json<Value>> {
    let known = tasks::catalogue();
    for (activity, actions) in &b {
        if !ACTIVITY_KEYS.contains(&activity.as_str()) {
            return Err(NpcError::BadRequest(format!("unknown activity '{activity}' (expected {ACTIVITY_KEYS:?})")));
        }
        if let Some(bad) = actions.iter().find(|a| !known.contains(&a.as_str())) {
            return Err(NpcError::BadRequest(format!("unknown action '{bad}'")));
        }
    }
    let mut d = doc(&op).await?;
    for (activity, actions) in b {
        set_row(&mut d.file, &activity, actions);
    }
    keep(&op, &d, "activity mapping edited").await?;
    info!(by = ?actor(&headers), "activity mapping edited");
    Ok(Json(json!({ "items": op.shared.schedule().activity_actions() })))
}

/// What each grid letter means, for the pattern editor: activity ids, which
/// the interface words in its own language.
pub(crate) async fn legend() -> Json<Value> {
    Json(json!({
        "hoursPerDay": 25,
        "letters": [
            { "letter": "T", "activity": "work" },
            { "letter": ".", "activity": "off" },
        ],
    }))
}

// ─── Villages ────────────────────────────────────────────────────────────────

pub(crate) async fn villages(State(op): State<Operator>) -> Result<Json<Value>> {
    let wd = WorldData::shared().ok_or_else(|| NpcError::Config("no world data loaded (see WORLD_DATA_DIR)".into()))?;
    let store = &op.shared.store;
    let counts = store.villages().await?;
    let workplaces: std::collections::HashMap<String, _> =
        store.workplaces().await?.into_iter().map(|w| (w.village_code.clone(), w)).collect();
    let slots = op.shared.roles.as_ref().map_or(0, |r| r.storekeeper_slots());
    let mining: Vec<Value> = wd
        .villages
        .of_kind(VillageKind::Mining)
        .map(|v| {
            let (npcs, storekeepers) = counts.get(&v.name).copied().unwrap_or((0, 0));
            json!({
                "name": v.name,
                "lon": v.lon,
                "lat": v.lat,
                "npcs": npcs,
                "storekeepers": storekeepers,
                "storekeeperSlots": slots,
                "workplace": workplaces.get(&v.name),
                "factory": wd.factory_for.get(&v.name),
            })
        })
        .collect();
    let factories: Vec<Value> = wd
        .villages
        .of_kind(VillageKind::Factory)
        .map(|v| json!({ "name": v.name, "lon": v.lon, "lat": v.lat }))
        .collect();
    Ok(Json(json!({ "planet": wd.config.planet, "mining": mining, "factories": factories })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WorkplaceBody {
    warehouse_id: Uuid,
    #[serde(default)]
    warehouse_code: Option<String>,
    #[serde(default)]
    scenename: Option<String>,
}

pub(crate) async fn set_workplace(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(b): Json<WorkplaceBody>,
) -> Result<Json<Value>> {
    let known = WorldData::shared().is_none_or(|wd| wd.villages.by_name(&code).is_some());
    if !known {
        return Err(NpcError::NotFound(format!("village {code}")));
    }
    let by = actor(&headers);
    let w = op
        .shared
        .store
        .set_workplace(&code, b.warehouse_id, b.warehouse_code.as_deref(), b.scenename.as_deref(), by.as_deref())
        .await?;
    info!(village = %code, warehouse = %b.warehouse_id, by = ?by, "workplace set");
    Ok(Json(json!({ "workplace": w })))
}

pub(crate) async fn delete_workplace(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Result<StatusCode> {
    if !op.shared.store.delete_workplace(&code).await? {
        return Err(NpcError::NotFound(format!("workplace of {code}")));
    }
    info!(village = %code, by = ?actor(&headers), "workplace unset");
    Ok(StatusCode::NO_CONTENT)
}

// ─── Tasks ───────────────────────────────────────────────────────────────────

pub(crate) async fn list_tasks(State(op): State<Operator>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&op, id)?;
    Ok(Json(json!({ "items": op.shared.store.tasks(id).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NewTask {
    kind: String,
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    force_online: bool,
}

pub(crate) async fn create_task(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(b): Json<NewTask>,
) -> Result<(StatusCode, Json<Value>)> {
    mine(&op, id)?;
    let params = b.params.unwrap_or_else(|| json!({}));
    tasks::validate(&b.kind, &params)?;
    let by = actor(&headers);
    let task: Task = op.shared.store.create_task(id, &b.kind, &params, b.force_online, by.as_deref()).await?;
    op.shared.board.tasks.lock().unwrap().insert(id);
    // Off its hours, `forceOnline` brings it in now.
    op.shared.board.wake.notify_one();
    info!(npc = %id, task = task.id, kind = %task.kind, by = ?by, "task given");
    Ok((StatusCode::CREATED, Json(json!({ "task": task }))))
}

pub(crate) async fn cancel_task(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path((id, task_id)): Path<(Uuid, i64)>,
) -> Result<Json<Value>> {
    match op.shared.store.cancel_task(id, task_id).await? {
        None => return Err(NpcError::NotFound(format!("task {task_id} of NPC {id}"))),
        Some(false) => return Err(NpcError::Conflict(format!("task {task_id} is already over"))),
        Some(true) => {}
    }
    op.shared.board.cancelled.lock().unwrap().insert(task_id);
    info!(npc = %id, task = task_id, by = ?actor(&headers), "task cancelled");
    let task = op.shared.store.task(task_id).await?;
    Ok(Json(json!({ "task": task })))
}

// ─── An NPC's configuration: its role, and what is set by hand over it ──────

/// The roster entry of one of its NPCs, or 404.
fn roster_npc(op: &Operator, id: Uuid) -> Result<crate::gateway::control::RosterNpc> {
    let roster = op.shared.board.roster.lock().unwrap();
    roster.0.iter().find(|n| n.id == id).cloned().ok_or_else(|| NpcError::NotFound(format!("NPC {id} of this client")))
}

/// The definition it is played on, if any (then nothing is set here: its owner edits it).
async fn definition_of(op: &Operator, id: Uuid) -> Result<Option<String>> {
    let npc = roster_npc(op, id)?;
    let declared = op.shared.store.declared().await?.into_iter().collect();
    let defs = Arc::clone(&op.shared.board.defs.read().unwrap());
    Ok(super::definition_for(&defs, &npc, &declared).map(|d| d.name.clone()))
}

async fn config_json(op: &Operator, id: Uuid) -> Result<Value> {
    if let Some(d) = definition_of(op, id).await? {
        return Ok(json!({ "npcId": id, "source": "definition", "definition": d,
            "assignment": null, "overrides": {}, "effective": null }));
    }
    let a = op.shared.store.assignment(id).await?;
    let o = op.shared.overrides.read().unwrap().get(&id).cloned().unwrap_or_default();
    let effective = a.as_ref().and_then(|a| op.shared.fields(id, a)).map(|f| overrides::effective(&f));
    Ok(json!({
        "npcId": id,
        "source": "role",
        "definition": null,
        "assignment": a.map(|a| json!({
            "role": a.role, "villageCode": a.village, "storekeeperSlot": a.slot,
            "warehouseId": a.depot, "scenename": a.depot_scene,
        })),
        "overrides": o,
        "effective": effective,
        "storekeeperSlots": op.shared.roles.as_ref().map_or(0, |r| r.storekeeper_slots()),
    }))
}

pub(crate) async fn config(State(op): State<Operator>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    Ok(Json(config_json(&op, id).await?))
}

/// The role it is given by hand, from what the patch says and what it has.
async fn assignment_from(
    op: &Operator,
    id: Uuid,
    patch: &serde_json::Map<String, Value>,
) -> Result<Option<Assignment>> {
    let roles = op.shared.roles.as_ref().ok_or_else(|| NpcError::Conflict("this client gives no roles".into()))?;
    let current = op.shared.store.assignment(id).await?;
    let role = match patch.get("role") {
        Some(Value::String(r)) => r.clone(),
        Some(_) => return Err(NpcError::BadRequest("'role' is malformed".into())),
        None => current.as_ref().map_or("villager".to_string(), |a| a.role.clone()),
    };
    let village = match patch.get("villageCode") {
        Some(Value::String(v)) => Some(v.clone()),
        Some(Value::Null) => None,
        Some(_) => return Err(NpcError::BadRequest("'villageCode' is malformed".into())),
        None => current.as_ref().and_then(|a| a.village.clone()),
    };
    if let (Some(v), Some(wd)) = (&village, WorldData::shared()) {
        if wd.villages.by_name(v).is_none() {
            return Err(NpcError::BadRequest(format!("unknown village '{v}'")));
        }
    }
    match role.as_str() {
        "unassigned" => Ok(None),
        "villager" => Ok(Some(Assignment { role, village, slot: None, depot: None, depot_scene: None })),
        "storekeeper" => {
            let village = village.ok_or_else(|| NpcError::BadRequest("a storekeeper has a village".into()))?;
            let slot = match patch.get("storekeeperSlot") {
                Some(v) => v.as_u64(),
                None => current.as_ref().and_then(|a| a.slot).map(u64::from),
            }
            .ok_or_else(|| NpcError::BadRequest("a storekeeper has a slot".into()))?;
            if slot == 0 || slot > u64::from(roles.storekeeper_slots()) {
                return Err(NpcError::BadRequest(format!("slot must be within 1..={}", roles.storekeeper_slots())));
            }
            let set = op.shared.store.workplace(&village).await?;
            let kept = current.filter(|a| a.village.as_deref() == Some(&village) && a.depot.is_some());
            let (depot, depot_scene) = match (set, kept) {
                (Some(w), _) => (w.warehouse_id.to_string(), w.scenename),
                (None, Some(a)) => (a.depot.unwrap_or_default(), a.depot_scene),
                (None, None) => {
                    return Err(NpcError::Conflict(format!(
                        "no warehouse known for {village}: set its workplace first"
                    )))
                }
            };
            Ok(Some(Assignment {
                role,
                village: Some(village),
                slot: Some(slot as u8),
                depot: Some(depot),
                depot_scene,
            }))
        }
        other => Err(NpcError::BadRequest(format!("unknown role '{other}' (storekeeper, villager, unassigned)"))),
    }
}

/// Change its role, and what is set by hand over it (`null`: back to its role).
/// Played at once if it is in game.
pub(crate) async fn patch_config(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(patch): Json<serde_json::Map<String, Value>>,
) -> Result<Json<Value>> {
    if let Some(d) = definition_of(&op, id).await? {
        return Err(NpcError::Conflict(format!("played on the definition '{d}': edit it in its studio")));
    }
    if patch.is_empty() {
        return Err(NpcError::BadRequest("at least one field is required".into()));
    }
    const ASSIGNMENT: [&str; 3] = ["role", "villageCode", "storekeeperSlot"];
    let (assign, over): (serde_json::Map<_, _>, serde_json::Map<_, _>) =
        patch.into_iter().partition(|(k, _)| ASSIGNMENT.contains(&k.as_str()));
    let current = op.shared.overrides.read().unwrap().get(&id).cloned().unwrap_or_default();
    let next = overrides::patched(&current, &over)?;
    // Only patterns and actions that exist.
    if let Some(p) = next.get("schedulePattern").and_then(Value::as_str) {
        if !op.shared.schedule().has_pattern(p) {
            return Err(NpcError::BadRequest(format!("unknown pattern '{p}'")));
        }
    }
    if let Some(a) = next.get("actionProfile").and_then(Value::as_array) {
        let known = tasks::catalogue();
        if let Some(bad) = a.iter().filter_map(Value::as_str).find(|n| !known.contains(n)) {
            return Err(NpcError::BadRequest(format!("unknown action '{bad}'")));
        }
    }
    let assignment = if assign.is_empty() {
        op.shared.store.assignment(id).await?
    } else {
        assignment_from(&op, id, &assign).await?
    };
    // What it would be made of must make a valid NPC.
    if let Some(a) = &assignment {
        if let Some(mut f) = op.shared.fields(Uuid::nil(), a) {
            overrides::apply(&mut f, &next);
            f.to_spec(&id.to_string(), "check").map_err(|e| NpcError::BadRequest(e.to_string()))?;
        }
    }
    let by = actor(&headers);
    if !assign.is_empty() {
        match &assignment {
            Some(a) => op.shared.store.set_assignment(id, a).await?,
            None => {
                op.shared.store.forget_assignment(id).await?;
            }
        }
    }
    op.shared.store.set_overrides(id, &next, by.as_deref()).await?;
    {
        let mut all = op.shared.overrides.write().unwrap();
        if next.is_empty() {
            all.remove(&id);
        } else {
            all.insert(id, next);
        }
    }
    op.shared.board.reconfigured.lock().unwrap().insert(id);
    info!(npc = %id, by = ?by, "configuration set by hand");
    Ok(Json(config_json(&op, id).await?))
}

/// Forget its role (not what is set by hand): it is given one again, at once if in game.
pub(crate) async fn reassign(
    State(op): State<Operator>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    if let Some(d) = definition_of(&op, id).await? {
        return Err(NpcError::Conflict(format!("played on the definition '{d}', not on a role")));
    }
    op.shared.store.forget_assignment(id).await?;
    op.shared.board.reconfigured.lock().unwrap().insert(id);
    info!(npc = %id, by = ?actor(&headers), "role forgotten by hand");
    Ok(Json(config_json(&op, id).await?))
}

// ─── Logs ────────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub(crate) struct LogsQuery {
    #[serde(default)]
    since: u64,
    #[serde(default)]
    level: Option<String>,
}

pub(crate) async fn logs(
    State(op): State<Operator>,
    Path(id): Path<Uuid>,
    Query(q): Query<LogsQuery>,
) -> Result<Json<Value>> {
    mine(&op, id)?;
    let level = match q.level.as_deref() {
        Some(l) => Some(l.parse::<Level>().map_err(|_| NpcError::BadRequest(format!("unknown level '{l}'")))?),
        None => None,
    };
    let items = crate::logs::hub().map(|h| h.lines(&id.to_string(), q.since, level)).unwrap_or_default();
    let last_seq = items.last().map_or(q.since, |l| l.seq);
    Ok(Json(json!({ "items": items, "lastSeq": last_seq })))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use tower::ServiceExt;

    use super::*;
    use crate::gateway::control::{GameClock, RosterNpc};

    async fn operator(schedules: &std::path::Path) -> Operator {
        let mut cfg = ClientConfig::reaching(vec![], "k".into(), false);
        cfg.schedules = schedules.to_path_buf();
        let store = Arc::new(Store::in_memory().await.unwrap());
        let shared = Arc::new(Shared {
            store,
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        Operator { cfg: Arc::new(cfg), shared }
    }

    async fn call(op: &Operator, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let req = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .header(ACTOR, "alice")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = routes().with_state(op.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    const DAY: &str = "TTTTTTTTTTTTTTTTTT.......";

    #[tokio::test]
    async fn patterns_are_edited_kept_and_played() {
        let dir = std::env::temp_dir().join(format!("npc-op-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("schedules.yaml");
        std::fs::write(&file, format!("schedules:\n  shipped:\n    days: [\"{DAY}\"]\n")).unwrap();
        let op = operator(&file).await;

        let (s, v) = call(&op, "GET", "/api/schedule/patterns", None).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["items"][0]["name"], "shipped");
        assert_eq!(v["items"][0]["source"], "import");

        let body = json!({ "name": "night", "description": "nuit", "days": [DAY] });
        let (s, v) = call(&op, "POST", "/api/schedule/patterns", Some(body.clone())).await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(
            (v["pattern"]["source"].as_str(), v["pattern"]["updatedBy"].as_str()),
            (Some("panel"), Some("alice"))
        );
        assert!(op.shared.schedule().has_pattern("night"), "played at once");
        assert!(op.shared.schedule().has_pattern("shipped"), "the file's kept beside it");
        assert_eq!(call(&op, "POST", "/api/schedule/patterns", Some(body)).await.0, StatusCode::CONFLICT);
        let bad = json!({ "days": ["TTX"] });
        assert_eq!(call(&op, "PUT", "/api/schedule/patterns/night", Some(bad)).await.0, StatusCode::BAD_REQUEST);

        // Kept across restarts: what the client loads at startup.
        let kept = kept_schedule(&op.shared.store).await.unwrap().unwrap();
        assert!(kept.schedules.contains_key("night") && kept.schedules.contains_key("shipped"));

        // The file again, without touching what was edited.
        let (s, v) = call(&op, "POST", "/api/schedule/import", Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["report"]["skipped"], json!(["shipped"]));

        let (s, v) = call(&op, "PUT", "/api/schedule/activity-actions", Some(json!({ "off": ["go_home"] }))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["items"]["off"], json!(["go_home"]));
        let bad = json!({ "off": ["fly"] });
        assert_eq!(call(&op, "PUT", "/api/schedule/activity-actions", Some(bad)).await.0, StatusCode::BAD_REQUEST);

        assert_eq!(call(&op, "DELETE", "/api/schedule/patterns/night", None).await.0, StatusCode::NO_CONTENT);
        assert!(!op.shared.schedule().has_pattern("night"));
        assert_eq!(call(&op, "GET", "/api/schedule/patterns/night", None).await.0, StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn tasks_are_given_to_its_own_npcs_only() {
        let op = operator(std::path::Path::new("/nonexistent")).await;
        let npc = Uuid::new_v4();
        let clock = GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 };
        op.shared
            .board
            .roster
            .lock()
            .unwrap()
            .0
            .push(RosterNpc { id: npc, name: "Zoé".into(), clock, may_play: true });

        let (s, v) = call(&op, "GET", "/api/task-kinds", None).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["kinds"][0]["kind"], "go_to_position");

        let task = json!({ "kind": "wait", "params": { "seconds": 30 } });
        let (s, v) = call(&op, "POST", &format!("/api/npcs/{npc}/tasks"), Some(task.clone())).await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!((v["task"]["status"].as_str(), v["task"]["createdBy"].as_str()), (Some("pending"), Some("alice")));
        assert!(op.shared.board.tasks.lock().unwrap().contains(&npc), "its brain is told");
        let id = v["task"]["id"].as_i64().unwrap();

        let other = Uuid::new_v4();
        assert_eq!(call(&op, "POST", &format!("/api/npcs/{other}/tasks"), Some(task)).await.0, StatusCode::NOT_FOUND);
        let bad = json!({ "kind": "wait", "params": { "seconds": 0 } });
        assert_eq!(call(&op, "POST", &format!("/api/npcs/{npc}/tasks"), Some(bad)).await.0, StatusCode::BAD_REQUEST);

        let (s, v) = call(&op, "DELETE", &format!("/api/npcs/{npc}/tasks/{id}"), None).await;
        assert_eq!((s, v["task"]["status"].as_str()), (StatusCode::OK, Some("cancelled")));
        assert!(op.shared.board.cancelled.lock().unwrap().contains(&id));
        assert_eq!(call(&op, "DELETE", &format!("/api/npcs/{npc}/tasks/{id}"), None).await.0, StatusCode::CONFLICT);

        let (s, v) = call(&op, "GET", &format!("/api/npcs/{npc}/logs?level=warn"), None).await;
        assert_eq!((s, v["lastSeq"].as_u64()), (StatusCode::OK, Some(0)));
    }

    #[tokio::test]
    async fn an_npc_is_configured_by_hand_over_its_role() {
        let mut op = operator(std::path::Path::new("/nonexistent")).await;
        let shared = Arc::get_mut(&mut op.shared).unwrap();
        shared.roles = Some(Arc::new(crate::roles::RoleTemplates::load("config/roles.yaml").unwrap()));
        let text = std::fs::read_to_string("config/schedules.yaml").unwrap();
        shared.schedule = std::sync::RwLock::new(Arc::new(Schedule::from_yaml(&text).unwrap()));
        let npc = Uuid::new_v4();
        let clock = GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 };
        op.shared
            .board
            .roster
            .lock()
            .unwrap()
            .0
            .push(RosterNpc { id: npc, name: "Zoé".into(), clock, may_play: true });
        let uri = format!("/api/npcs/{npc}/config");

        let (s, v) = call(&op, "GET", &uri, None).await;
        assert_eq!((s, v["source"].as_str(), &v["assignment"]), (StatusCode::OK, Some("role"), &Value::Null));

        let bad = json!({ "role": "villager", "schedulePattern": "nope" });
        assert_eq!(call(&op, "PATCH", &uri, Some(bad)).await.0, StatusCode::BAD_REQUEST);

        let patch = json!({
            "role": "villager",
            "villageCode": "M0001",
            "schedulePattern": "storekeeper_2",
            "actionConfig": { "take_a_walk": { "radius_m": 10 } },
        });
        let (s, v) = call(&op, "PATCH", &uri, Some(patch)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["effective"]["schedulePattern"], "storekeeper_2");
        assert_eq!(v["effective"]["actionConfig"]["take_a_walk"]["radius_m"], 10);
        assert_eq!(v["assignment"]["role"], "villager");
        assert!(op.shared.board.reconfigured.lock().unwrap().remove(&npc), "its brain takes it now");
        assert!(op.shared.store.overrides().await.unwrap().contains_key(&npc), "kept");

        // A storekeeper needs its village's warehouse.
        let keeper = json!({ "role": "storekeeper", "storekeeperSlot": 1 });
        assert_eq!(call(&op, "PATCH", &uri, Some(keeper.clone())).await.0, StatusCode::CONFLICT);
        op.shared.store.set_workplace("M0001", Uuid::new_v4(), None, None, None).await.unwrap();
        let (s, v) = call(&op, "PATCH", &uri, Some(keeper)).await;
        assert_eq!((s, v["assignment"]["storekeeperSlot"].as_u64()), (StatusCode::OK, Some(1)));
        assert_eq!(v["effective"]["schedulePattern"], "storekeeper_2", "set by hand, over the slot's own");

        let (_, v) = call(&op, "PATCH", &uri, Some(json!({ "schedulePattern": null }))).await;
        assert_eq!(v["overrides"].get("schedulePattern"), None, "back to its role");
        assert_eq!(call(&op, "PATCH", &uri, Some(json!({ "notes": "x" }))).await.0, StatusCode::BAD_REQUEST);

        let (s, v) = call(&op, "POST", &format!("/api/npcs/{npc}/reassign"), None).await;
        assert_eq!((s, &v["assignment"]), (StatusCode::OK, &Value::Null));
        assert_eq!(
            call(&op, "GET", &format!("/api/npcs/{}/config", Uuid::new_v4()), None).await.0,
            StatusCode::NOT_FOUND
        );
    }
}
