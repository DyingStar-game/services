//! Database integration tests (see `testdb`).

use uuid::Uuid;

use super::{events, npcs, testdb};

fn new_npc(n: usize) -> npcs::NewNpc {
    npcs::NewNpc {
        id: Uuid::new_v4(),
        login: format!("npc-{n:08x}"),
        password_enc: vec![0; 40],
        first_name: "Test".into(),
        last_name: format!("N{n}"),
        display_name: format!("Test N{n}"),
        planet: None,
        created_by: None,
    }
}

#[tokio::test]
async fn an_npc_is_an_identity_a_planet_and_a_holder() {
    let Some(pool) = testdb::fresh().await else { return };
    let ids: Vec<Uuid> = {
        let mut v = Vec::new();
        for n in 0..4 {
            v.push(npcs::insert(&pool, &new_npc(n)).await.unwrap().id);
        }
        v
    };
    assert_eq!(npcs::counts(&pool).await.unwrap(), (4, 0), "held by no token yet");
    let mut row = npcs::require(&pool, ids[1]).await.unwrap();
    row.planet = Some("tarsis_3".into());
    row.notes = Some("n".into());
    let row = npcs::save(&pool, &row).await.unwrap();
    assert_eq!(row.planet.as_deref(), Some("tarsis_3"));
    assert!(npcs::display_name_taken(&pool, "test n1").await.unwrap());
    npcs::touch_seen(&pool, ids[0]).await.unwrap();
    assert!(npcs::require(&pool, ids[0]).await.unwrap().last_seen_at.is_some());
    let (found, total) =
        npcs::list(&pool, &npcs::NpcFilter { q: Some("N3".into()), ..Default::default() }).await.unwrap();
    assert_eq!((found.len(), total), (1, 1));
    assert!(npcs::delete(&pool, ids[3]).await.unwrap());
}

#[tokio::test]
async fn events_batch_survives_a_deleted_npc_and_prunes() {
    let Some(pool) = testdb::fresh().await else { return };
    let n = new_npc(1);
    npcs::insert(&pool, &n).await.unwrap();
    let ev = |npc_id, days_ago: i64| events::NewEvent {
        npc_id,
        ts: time::OffsetDateTime::now_utc() - time::Duration::days(days_ago),
        kind: "test".into(),
        level: "info",
        message: "m".into(),
        data: None,
    };
    events::insert_batch(&pool, &[ev(Some(n.id), 0), ev(Some(Uuid::new_v4()), 0), ev(None, 10)]).await.unwrap();
    let all = events::list(&pool, None, &Default::default()).await.unwrap();
    assert_eq!(all.len(), 2, "the event of the unknown NPC is skipped");
    assert_eq!(events::prune(&pool, 7).await.unwrap(), 1);
}

/// A database of the service of `develop` (migration 0001 only, its NPCs in
/// it) migrated to this one: no NPC is lost, the cluster client's token holds
/// them all, and what the service knew of them waits for that client, once.
#[tokio::test]
async fn the_npcs_of_develop_survive_the_migration() {
    let Ok(base) = std::env::var("NPC_TEST_DATABASE_URL") else {
        eprintln!("NPC_TEST_DATABASE_URL unset; skipping database test");
        return;
    };
    let admin = sqlx::PgPool::connect(&base).await.unwrap();
    let name = format!("npc_test_{}", Uuid::new_v4().simple());
    sqlx::query(&format!("CREATE DATABASE {name}")).execute(&admin).await.unwrap();
    let (server, _) = base.rsplit_once('/').unwrap();
    let pool = sqlx::PgPool::connect(&format!("{server}/{name}")).await.unwrap();

    // `develop`: its one migration, and its data.
    let all = sqlx::migrate!("./migrations");
    let mut develop = sqlx::migrate::Migrator::new(std::path::Path::new("./migrations")).await.unwrap();
    develop.migrations = std::borrow::Cow::Owned(all.migrations.iter().take(1).cloned().collect());
    develop.run(&pool).await.unwrap();
    let (keeper, villager, locked, off) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let depot = Uuid::new_v4();
    sqlx::raw_sql(&format!(
        "INSERT INTO schedule_patterns (name, days, source, updated_by) VALUES
           ('storekeeper_1', ARRAY['TTTTTaar.................'], 'import', NULL),
           ('night', ARRAY['tTTTTaar.................'], 'panel', 'alice');
         INSERT INTO activity_actions (activity, actions) VALUES ('meal', ARRAY['go_to_meal']);
         INSERT INTO village_workplaces (village_code, warehouse_id, scenename, source) VALUES
           ('M0001', '{depot}', 'cargo_depot.tscn', 'manual');
         INSERT INTO npcs (id, login, password_enc, first_name, last_name, display_name, enabled, role, role_locked,
                           village_code, storekeeper_slot, schedule_pattern, action_profile, place_where_work) VALUES
           ('{keeper}', 'npc-k', '\\x00', 'Kai', 'Rive', 'Kai Rive', TRUE, 'storekeeper', FALSE, 'M0001', 1,
            'storekeeper_1', ARRAY['going_to_work','go_to_meal'],
            '{{\"uuid\": \"{depot}\", \"planet\": \"tarsis\", \"position\": {{\"x\": 1, \"y\": 0, \"z\": 2}}}}'),
           ('{villager}', 'npc-v', '\\x00', 'Lia', 'Mont', 'Lia Mont', TRUE, 'villager', FALSE, 'M0001', NULL, NULL,
            ARRAY['take_a_walk'], NULL),
           ('{locked}', 'npc-l', '\\x00', 'Eli', 'Sorn', 'Eli Sorn', TRUE, 'villager', TRUE, 'M0001', NULL, 'night',
            ARRAY['take_a_walk'], NULL),
           ('{off}', 'npc-o', '\\x00', 'Ora', 'Vel', 'Ora Vel', FALSE, 'unassigned', FALSE, NULL, NULL, NULL,
            ARRAY[]::TEXT[], NULL);"
    ))
    .execute(&pool)
    .await
    .unwrap();

    // This branch: every other migration, then the service starts.
    all.run(&pool).await.unwrap();
    let token = super::gateway_tokens::ensure_provisioned(&pool, &format!("npcgw_{}", "k".repeat(40))).await.unwrap();
    let mut held = super::gateway_tokens::npcs(&pool, token.id).await.unwrap();
    held.sort();
    let mut want = vec![keeper, villager, locked, off];
    want.sort();
    assert_eq!(held, want, "no NPC lost: the cluster client holds them all");
    for id in [keeper, villager, locked, off] {
        assert!(npcs::require(&pool, id).await.is_ok(), "its identity is kept");
    }
    assert_eq!(npcs::require(&pool, keeper).await.unwrap().planet.as_deref(), Some("tarsis"));

    // What the service knew, for the cluster client.
    let legacy = super::legacy::read(&pool).await.unwrap().expect("waiting for the cluster client");
    assert_eq!(legacy["npcs"].as_array().unwrap().len(), 4);
    let k = legacy["npcs"].as_array().unwrap().iter().find(|n| n["npcId"] == keeper.to_string()).unwrap();
    assert_eq!(
        (k["role"].as_str(), k["slot"].as_i64(), k["village"].as_str()),
        (Some("storekeeper"), Some(1), Some("M0001"))
    );
    let o = legacy["npcs"].as_array().unwrap().iter().find(|n| n["npcId"] == off.to_string()).unwrap();
    assert_eq!(o["enabled"], false);
    assert_eq!(legacy["patterns"].as_array().unwrap().len(), 2);
    assert_eq!(legacy["workplaces"][0]["warehouseId"], depot.to_string());
    // It parses as the client reads it.
    let parsed: crate::client::legacy::Legacy = serde_json::from_value(legacy).unwrap();
    assert_eq!(parsed.npcs.len(), 4);

    // Taken over: dropped; asked again, nothing.
    super::legacy::drop_all(&pool).await.unwrap();
    assert!(super::legacy::read(&pool).await.unwrap().is_none());
    // A second start adopts nothing more, and loses nothing.
    super::gateway_tokens::ensure_provisioned(&pool, &format!("npcgw_{}", "k".repeat(40))).await.unwrap();
    assert_eq!(super::gateway_tokens::npcs(&pool, token.id).await.unwrap().len(), 4);
}

/// A renamed NPC keeps its id, its moderation and its former names, by which a
/// moderator still finds it.
#[tokio::test]
async fn a_renamed_npc_is_found_by_its_former_name() {
    let Some(pool) = testdb::fresh().await else { return };
    let id = npcs::insert(&pool, &new_npc(1)).await.unwrap().id;
    super::moderation::set_banned(&pool, id, true).await.unwrap();
    npcs::name_changed(&pool, id, "Test N1", "Hugo Marest", "token local", true).await.unwrap();
    let mut row = npcs::require(&pool, id).await.unwrap();
    row.first_name = "Hugo".into();
    row.last_name = "Marest".into();
    row.display_name = "Hugo Marest".into();
    npcs::save(&pool, &row).await.unwrap();

    let names = npcs::names(&pool, id).await.unwrap();
    assert_eq!(
        (names[0].old_name.as_str(), names[0].new_name.as_str(), names[0].by_client),
        ("Test N1", "Hugo Marest", true)
    );
    assert!(npcs::last_client_rename(&pool, id).await.unwrap().is_some());
    let (found, _) =
        npcs::list(&pool, &npcs::NpcFilter { q: Some("test n1".into()), ..Default::default() }).await.unwrap();
    assert_eq!(found.iter().map(|r| r.id).collect::<Vec<_>>(), [id], "found by its former name");
    assert!(super::moderation::get(&pool, id).await.unwrap().banned, "its sanction follows it");
}

#[tokio::test]
async fn the_speech_blocklist_is_kept_and_put_in_force() {
    use crate::{db::speech, gateway::speech_filter::SpeechFilter};
    let Some(pool) = testdb::fresh().await else { return };
    let e = speech::add(&pool, "merdique", Some("admin")).await.unwrap().expect("added");
    assert!(speech::add(&pool, "merdique", None).await.unwrap().is_none(), "no twice");
    assert_eq!(SpeechFilter::reload(&pool).await.unwrap(), 1);
    assert!(SpeechFilter::global().blocks("Tu es MERDIQUE"));
    assert!(speech::remove(&pool, e.id).await.unwrap());
    assert!(!speech::remove(&pool, e.id).await.unwrap());
    SpeechFilter::reload(&pool).await.unwrap();
    assert!(!SpeechFilter::global().blocks("Tu es MERDIQUE"));
}

#[tokio::test]
async fn a_player_reports_an_npc_a_little_and_the_staff_handles_it() {
    use crate::db::reports;
    let Some(pool) = testdb::fresh().await else { return };
    let (npc, other, me) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    assert!(reports::add(&pool, npc, me, "speech", "rude").await.unwrap().is_some());
    assert!(reports::add(&pool, npc, me, "speech", "again").await.unwrap().is_none(), "the same NPC once a day");
    for _ in 0..(reports::PER_HOUR - 1) {
        assert!(reports::add(&pool, Uuid::new_v4(), me, "other", "").await.unwrap().is_some());
    }
    assert!(reports::add(&pool, other, me, "other", "").await.unwrap().is_none(), "too many in the hour");
    let open = reports::list(&pool, true, Some(npc), 10).await.unwrap();
    assert_eq!(open.len(), 1);
    assert!(reports::handle(&pool, open[0].id, "mod").await.unwrap());
    assert!(!reports::handle(&pool, open[0].id, "mod").await.unwrap(), "once");
    assert!(reports::list(&pool, true, Some(npc), 10).await.unwrap().is_empty());
    assert_eq!(reports::list(&pool, false, Some(npc), 10).await.unwrap().len(), 1);
}
