//! Infra repairs (ADR 0022): ARES Infra has the objects players damaged repaired. Unlike a breakdown,
//! nothing is broken here: a game server reports what Charpy really damaged (under 60 % health), the
//! simulator offers its repair from the nearest village, however far the object lies, and charges what
//! the repair cost the federation to the player who caused the damage.
//!
//! The repair is the game's (the repair wrench, up to the field ceiling): the game server confirms the
//! mission's objective when the player who holds it repairs, and says when anybody repaired. Somebody
//! else than the holder: the mission is cancelled and its holder paid a compensation for the trip.

use std::collections::HashMap;

use serde_json::json;
use tracing::info;
use uuid::Uuid;

use super::breakdowns::MachineName;
use super::inspections::REWARD_PER_KM;
use super::publisher::{find_by_script, giver_in, village_poi, zones_of};
use super::TickReport;
use crate::clients::{DamageFact, MissionSummary, NewMission, INSUFFICIENT_FUNDS_CODES};
use crate::db::catalog::Federation;
use crate::db::damages::{self, Report};
use crate::db::world::{self, Village};
use crate::error::Result;
use crate::pricing;
use crate::state::AppState;

/// What any repair pays: the work on the object.
pub const REWARD_FLOOR: i64 = 1_500;
/// The drive is paid up to this distance from the village (m): an object lost further pays no more, and
/// neither does its fine.
pub const REWARD_MAX_DISTANCE_M: f64 = 40_000.0;
/// How long a player has to repair once the mission is taken (hours).
pub const REPAIR_HOURS: i32 = 3;
/// The standing domain the unpaid part of a fine is taken from: the category of the repair missions.
pub const STANDING_DOMAIN: &str = "divers";
/// Credits of a fine left unpaid for one point of standing lost.
pub const CREDITS_PER_STANDING_POINT: i64 = 100;
/// Standing lost at most for one fine.
pub const MAX_STANDING_PER_FINE: i64 = 100;

/// What the repair of an object [distance_m] from the centre of a village of radius [village_radius_m]
/// pays: the floor, and the drive out of the village (capped).
pub fn reward(distance_m: f64, village_radius_m: f64) -> i64 {
    let drive_km = (distance_m - village_radius_m).clamp(0.0, REWARD_MAX_DISTANCE_M) / 1_000.0;
    REWARD_FLOOR + (REWARD_PER_KM * drive_km).round() as i64
}

/// The active village among [villages] nearest to [at], however far, with its distance (m).
pub fn nearest_village(villages: &[Village], at: [f64; 3]) -> Option<(&Village, f64)> {
    villages
        .iter()
        .filter(|v| v.active)
        .filter_map(|v| Some((v, distance(v, at)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The distance (m) from [village]'s centre to [at]; None when the village has no position.
pub fn distance(village: &Village, at: [f64; 3]) -> Option<f64> {
    let (x, y, z) = (village.x?, village.y?, village.z?);
    Some(((x - at[0]).powi(2) + (y - at[1]).powi(2) + (z - at[2]).powi(2)).sqrt())
}

/// What a player who held the mission is paid when another one repaired first: [share] of [reward].
pub fn compensation(reward: i64, share: f64) -> i64 {
    (reward as f64 * share.clamp(0.0, 1.0)).round() as i64
}

/// A fine of [amount] on a player who holds [balance]: (debited, left unpaid).
pub fn split_fine(amount: i64, balance: i64) -> (i64, i64) {
    let debited = amount.min(balance).max(0);
    (debited, amount.max(0) - debited)
}

/// The standing points lost for [unpaid] credits of a fine.
pub fn standing_for(unpaid: i64) -> i64 {
    if unpaid <= 0 {
        return 0;
    }
    ((unpaid + CREDITS_PER_STANDING_POINT - 1) / CREDITS_PER_STANDING_POINT).min(MAX_STANDING_PER_FINE)
}

/// The name of an object of [kind] in a mission's text; "object" for a kind unknown here.
#[rustfmt::skip]
pub fn object_name(kind: &str) -> MachineName {
    let (en, fr, fr_the, fr_it) = match kind {
        "crate" => ("crate", "caisse", "la caisse", "la"),
        "pallet" => ("pallet", "palette", "la palette", "la"),
        "container" => ("shipping container", "conteneur", "le conteneur", "le"),
        "pallet_transporter" => ("pallet transporter", "transpalette", "le transpalette", "le"),
        "lamppost" => ("lamppost", "lampadaire", "le lampadaire", "le"),
        "truck" => ("truck", "camion", "le camion", "le"),
        "spaceship" => ("spaceship", "vaisseau", "le vaisseau", "le"),
        _ => ("object", "objet", "l'objet", "le"),
    };
    MachineName { en, fr, fr_the, fr_it }
}

/// Reads the missions that ended, cancels those of reports closed or deferred, reprices the untaken ones
/// of objects that moved, offers the repair of every open report that has no mission (up to
/// `sim_damages_open`), then pays what is owed and charges the fines. Returns `true` when the treasury
/// could not pay.
pub async fn run(st: &AppState, fed: &Federation, offered: &[MissionSummary], report: &mut TickReport) -> Result<bool> {
    damages::expire_unseen(&st.pool, fed.id, st.cfg.sim_damages_unseen_days).await?;
    let mut rows = damages::pending(&st.pool, fed.id).await?;
    close_ended(st, fed, &rows).await?;
    rows = damages::pending(&st.pool, fed.id).await?;
    let villages: HashMap<Uuid, Village> = world::active_villages(&st.pool, fed.id).await?.into_iter().map(|v| (v.id, v)).collect();
    let now = time::OffsetDateTime::now_utc();

    // Missions to take back: the report is closed (repaired, gone, expired), or nobody took it and it
    // is no longer what it should be (the vehicle is driven again, the object moved: another price).
    for row in rows.iter().filter(|r| r.mission_id.is_some()) {
        let mission = row.mission_id.unwrap_or_default();
        let untaken = offered.iter().find(|m| m.id == mission);
        let outdated = row.is_open()
            && untaken.is_some_and(|m| {
                row.publish_after > now
                    || m.credits().is_some_and(|paid| pricing::needs_repricing(paid, current_reward(row, &villages), 0.0))
            });
        if row.is_open() && !outdated {
            continue;
        }
        match st.clients.mission.cancel(mission).await {
            // Over on the mission's side: read by close_ended at the next tick (a completed mission paid).
            Err(e) if e.upstream_status() == Some(409) => {}
            Err(e) => report.error("cancel infra repair", e),
            Ok(()) => {
                let owed = row.holder_id.and(row.published_reward).map(|r| compensation(r, st.cfg.sim_damages_compensation_share));
                match owed.filter(|amount| *amount > 0 && row.closed_as.as_deref() == Some("repaired")) {
                    Some(amount) => damages::owe_compensation(&st.pool, row.id, amount).await?,
                    None => damages::clear_mission(&st.pool, row.id).await?,
                }
                info!(object = %row.object_id, open = row.is_open(), "infra repair mission cancelled");
            }
        }
    }
    rows = damages::pending(&st.pool, fed.id).await?;

    let mut funds_short = false;
    let mut published = rows.iter().filter(|r| r.is_open() && r.mission_id.is_some()).count();
    for row in rows.iter().filter(|r| r.is_open() && r.mission_id.is_none() && r.publish_after <= now) {
        if published >= st.cfg.sim_damages_open {
            break;
        }
        let Some(village) = villages.get(&row.village_id) else { continue };
        match publish(st, fed, village, row).await {
            Ok(()) => {
                published += 1;
                report.infra_repairs_published += 1;
            }
            Err(e) if e.upstream_code().is_some_and(|c| INSUFFICIENT_FUNDS_CODES.contains(&c)) => funds_short = true,
            Err(e) => report.error("publish infra repair", e),
        }
    }

    for row in rows.iter().filter(|r| r.compensation.is_some() && r.paid_out.is_none()) {
        match pay_compensation(st, fed, &villages, row).await {
            Ok(()) => {}
            Err(e) if e.upstream_code().is_some_and(|c| INSUFFICIENT_FUNDS_CODES.contains(&c)) => funds_short = true,
            Err(e) => report.error("infra compensation", e),
        }
    }

    for row in damages::pending(&st.pool, fed.id).await?.iter().filter(|r| r.paid_out.is_some() && r.fine_settled_at.is_none()) {
        let Some(culprit) = row.culprit_id else { continue };
        match fine(st, fed, &villages, row, culprit).await {
            Ok(true) => report.fines_settled += 1,
            Ok(false) => {}
            Err(e) => report.error("infra fine", e),
        }
    }
    Ok(funds_short)
}

/// What [row]'s repair pays now, from where its object lies.
fn current_reward(row: &Report, villages: &HashMap<Uuid, Village>) -> i64 {
    let radius = villages.get(&row.village_id).and_then(|v| v.radius_m).unwrap_or(0.0);
    reward(row.distance_m, radius)
}

/// Reads the missions that ended: completed, the reward was paid (the fine follows); cancelled or
/// expired, the object gets another mission if still damaged. A mission cancelled for a report repaired
/// by somebody else than its holder, whose cancel was not recorded, still owes the compensation.
async fn close_ended(st: &AppState, fed: &Federation, rows: &[Report]) -> Result<()> {
    let Some(oldest) = rows.iter().filter(|r| r.mission_id.is_some()).filter_map(|r| r.published_at).min() else { return Ok(()) };
    let since = Some(oldest - time::Duration::hours(1));
    for status in ["completed", "cancelled", "expired"] {
        for m in st.clients.mission.list("politics", fed.political_entity_id, status, since).await? {
            let Some(row) = rows.iter().find(|r| r.mission_id == Some(m.id)) else { continue };
            let reward = row.published_reward.or_else(|| m.credits()).unwrap_or(0);
            match status {
                "completed" => damages::completed(&st.pool, row.id, reward).await?,
                "cancelled" if row.holder_id.is_some() && row.closed_as.as_deref() == Some("repaired") => {
                    damages::owe_compensation(&st.pool, row.id, compensation(reward, st.cfg.sim_damages_compensation_share)).await?
                }
                _ => damages::clear_mission(&st.pool, row.id).await?,
            }
            info!(object = %row.object_id, status, "infra repair mission ended");
        }
    }
    Ok(())
}

async fn publish(st: &AppState, fed: &Federation, village: &Village, row: &Report) -> Result<()> {
    let poi = village_poi(st, fed, village.id).await?;
    let amount = reward(row.distance_m, village.radius_m.unwrap_or(0.0));
    let mut mission = build_mission(fed, village, row, poi, amount);
    // Offered in its village, at the town hall, wherever the object lies.
    mission.zones = zones_of(&poi.into_iter().collect::<Vec<_>>());
    let created = match st.clients.mission.create(&mission).await {
        Ok(m) => m,
        Err(e) if e.upstream_code() == Some("DUPLICATE_SCRIPT_ID") => find_by_script(st, fed, &mission.script_id).await?,
        Err(e) => return Err(e),
    };
    damages::set_published(&st.pool, row.id, created.id, amount).await?;
    info!(object = %row.object_id, village = %village.code, mission = %created.id, amount, "infra repair published");
    Ok(())
}

/// Pays [row]'s compensation to the player who held its mission, out of the treasury, once.
async fn pay_compensation(st: &AppState, fed: &Federation, villages: &HashMap<Uuid, Village>, row: &Report) -> Result<()> {
    let (Some(holder), Some(amount)) = (row.holder_id, row.compensation) else { return Ok(()) };
    let key = format!("infra-comp:{}", row.id);
    let reference = format!("{} Infra: compensation", fed.name);
    st.clients.economie.debit_treasury(fed.political_entity_id, amount, &fed.currency, &key, &reference).await?;
    st.clients.economie.credit_player(holder, amount, &fed.currency, &key, &reference).await?;
    if damages::compensation_paid(&st.pool, row.id).await? {
        let village = villages.get(&row.village_id).map(|v| v.name.as_str()).unwrap_or_default();
        let note = json!({ "type": "infra.compensation", "data": {
            "amount": amount, "currency": fed.currency, "village": village, "kind": row.kind } });
        if let Err(e) = st.clients.social.notify_player(holder, &note).await {
            tracing::warn!(error = %e, "infra compensation notification lost");
        }
        info!(object = %row.object_id, %holder, amount, "infra compensation paid");
    }
    Ok(())
}

/// Charges [culprit] what [row]'s repair cost the federation, or has the laws judge it: debited under one key (as much as they
/// hold), credited back to the treasury, the rest taken as standing. Returns whether this call settled it.
async fn fine(st: &AppState, fed: &Federation, villages: &HashMap<Uuid, Village>, row: &Report, culprit: Uuid) -> Result<bool> {
    let owed = row.paid_out.unwrap_or(0).max(0);
    if !st.cfg.sim_damages_fines || owed == 0 {
        return damages::settle_fine(&st.pool, row.id, 0, 0).await;
    }
    let key = format!("infra-fine:{}", row.id);
    // The laws of the village judge it (ADR 0023), but for a fine already begun here: its debit may be made.
    if st.cfg.law_api_url.is_some() && row.fine_planned.is_none() {
        let fact = DamageFact {
            key,
            village: row.village_id,
            player: culprit,
            object: row.object_id,
            kind: row.kind.clone(),
            cost: owed,
            at: row.reported_at,
        };
        st.clients.law.report_damage(&fact).await?;
        return damages::settle_fine(&st.pool, row.id, 0, 0).await;
    }
    let reference = format!("{} Infra: fine for damage", fed.name);
    let mut planned = match row.fine_planned {
        Some(p) => p,
        None => {
            damages::plan_fine(&st.pool, row.id, owed).await?;
            owed
        }
    };
    if planned > 0 {
        if let Err(e) = st.clients.economie.debit_player(culprit, planned, &fed.currency, &key, &reference).await {
            if !e.upstream_code().is_some_and(|c| INSUFFICIENT_FUNDS_CODES.contains(&c)) {
                return Err(e);
            }
            // Nothing was taken under the key: plan what the player holds, never more than before.
            let balance = st.clients.economie.player_balance(culprit, &fed.currency).await?;
            planned = split_fine(planned, balance).0;
            damages::plan_fine(&st.pool, row.id, planned).await?;
            if planned > 0 {
                st.clients.economie.debit_player(culprit, planned, &fed.currency, &key, &reference).await?;
            }
        }
        st.clients.economie.credit_treasury(fed.political_entity_id, planned, &fed.currency, &key, &reference).await?;
    }
    let unpaid = owed - planned;
    let standing = standing_for(unpaid);
    if !damages::settle_fine(&st.pool, row.id, planned, standing).await? {
        return Ok(false);
    }
    if standing > 0 {
        if let Err(e) = st.clients.social.add_standing(culprit, STANDING_DOMAIN, -standing).await {
            tracing::warn!(error = %e, %culprit, standing, "infra fine standing not applied");
        }
    }
    let village = villages.get(&row.village_id).map(|v| v.name.as_str()).unwrap_or_default();
    let note = json!({ "type": "infra.fine", "data": {
        "amount": planned, "unpaid": unpaid, "standing": standing, "currency": fed.currency,
        "village": village, "kind": row.kind } });
    if let Err(e) = st.clients.social.notify_player(culprit, &note).await {
        tracing::warn!(error = %e, "infra fine notification lost");
    }
    info!(object = %row.object_id, %culprit, debited = planned, unpaid, standing, "infra fine settled");
    Ok(true)
}

/// The mission that has [row]'s object repaired for [amount], [poi] its village's place in `inventory`.
pub fn build_mission(fed: &Federation, village: &Village, row: &Report, poi: Option<Uuid>, amount: i64) -> NewMission {
    let name = object_name(&row.kind);
    let km = (row.distance_m / 1_000.0).round() as i64;
    let title = format!("Solo \u{b7} Repair a damaged {} ({})", name.en, village.name);
    let title_fr = format!("Solo \u{b7} R\u{e9}paration : {} ab\u{ee}m\u{e9}{} ({})", name.fr, if name.fr_it == "la" { "e" } else { "" }, village.name);
    let objective = format!("Repair the {} with the repair wrench", name.en);
    let objective_fr = format!("R\u{e9}parez {} avec la cl\u{e9} de r\u{e9}paration", name.fr_the);
    let description = format!("{} Infra maintenance order, {km} km from {}.", fed.name, village.name);
    let description_fr = format!("Ordre de maintenance {} Infra, \u{e0} {km} km de {}.", fed.name, village.name);
    NewMission {
        title_i18n: Some(json!({ "en": title, "fr": title_fr })),
        description_i18n: Some(json!({ "en": description, "fr": description_fr })),
        title,
        description,
        kind: "dynamic",
        category: "divers",
        issuer_type: "politics",
        issuer_id: fed.political_entity_id,
        rewards: vec![json!({ "type": "credits", "currency": fed.currency, "amount": amount })],
        escrow: Some(json!({ "payerType": "politics", "payerId": fed.political_entity_id })),
        script_id: format!("usim:infra:{}:{}", row.id, row.attempts),
        objectives: vec![json!({
            // Confirmed by the game server once the player who holds it has repaired the object.
            "type": "manual",
            "title": objective,
            "titleI18n": { "en": objective, "fr": objective_fr },
            "locationTo": {
                "name": village.name,
                "scene": fed.planet_internal_name,
                "village": village.name,
                "villageId": village.id,
                "poiUuid": poi,
                "machineId": row.object_id,
                "machineKind": row.kind,
                "position": { "x": row.x, "y": row.y, "z": row.z },
                "distanceM": row.distance_m.round(),
            },
            "params": {},
            "payload": {
                "source": "universesimulator",
                "damageId": row.id,
                // The game finds the object to repair by it, like a broken machine.
                "machineId": row.object_id,
                "machineKind": row.kind,
                "issuer": { "name": fed.name, "kind": fed.kind },
            },
        })],
        // The repair is the whole job: paid when the object is repaired, nothing to turn in.
        auto_complete: true,
        giver: giver_in(&fed.name, "infra"),
        zones: Vec::new(),
        max_assignees: 1,
        assignment_deadline_hours: Some(REPAIR_HOURS),
        expires_in_hours: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn village(id: u128, x: f64, active: bool) -> Village {
        Village {
            id: Uuid::from_u128(id),
            code: format!("V{id}"),
            name: format!("V{id}"),
            federation_id: Uuid::nil(),
            political_entity_id: Uuid::nil(),
            village_type: None,
            population: 0,
            radius_m: Some(300.0),
            x: Some(x),
            y: Some(0.0),
            z: Some(0.0),
            main_warehouse_id: None,
            active,
            refines: false,
        }
    }

    #[test]
    fn a_repair_pays_the_work_and_the_drive_out_of_the_village() {
        assert_eq!(reward(0.0, 300.0), REWARD_FLOOR, "in the village: the work only");
        assert_eq!(reward(10_300.0, 300.0), REWARD_FLOOR + 3_500, "10 km out of it");
        assert_eq!(reward(500_000.0, 300.0), REWARD_FLOOR + 14_000, "the drive is paid up to 40 km");
    }

    #[test]
    fn the_nearest_active_village_gives_the_repair_however_far() {
        let villages = [village(1, 0.0, true), village(2, 60_000.0, true), village(3, 59_000.0, false)];
        let (v, d) = nearest_village(&villages, [55_000.0, 0.0, 0.0]).unwrap();
        assert_eq!(v.id, Uuid::from_u128(2), "an inactive village gives nothing");
        assert_eq!(d, 5_000.0);
        assert!(nearest_village(&[], [0.0; 3]).is_none());
    }

    #[test]
    fn a_fine_takes_what_the_player_holds_and_the_rest_in_standing() {
        assert_eq!(split_fine(1_500, 10_000), (1_500, 0));
        assert_eq!(split_fine(1_500, 400), (400, 1_100));
        assert_eq!(split_fine(1_500, 0), (0, 1_500));
        assert_eq!(standing_for(0), 0);
        assert_eq!(standing_for(1_100), 11);
        assert_eq!(standing_for(1_101), 12, "a started hundred counts");
        assert_eq!(standing_for(1_000_000), MAX_STANDING_PER_FINE);
    }

    #[test]
    fn the_holder_beaten_to_the_repair_is_paid_a_share() {
        assert_eq!(compensation(3_000, 0.5), 1_500);
        assert_eq!(compensation(3_000, 0.0), 0);
        assert_eq!(compensation(3_000, 2.0), 3_000);
    }

    #[test]
    fn an_object_unknown_here_is_an_object() {
        assert_eq!(object_name("lamppost").fr_the, "le lampadaire");
        assert_eq!(object_name("teapot").en, "object");
    }
}
