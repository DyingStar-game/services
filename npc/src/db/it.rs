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
        enabled: n.is_multiple_of(2),
        planet: None,
        created_by: None,
    }
}

#[tokio::test]
async fn an_npc_is_an_identity_and_a_planet() {
    let Some(pool) = testdb::fresh().await else { return };
    let ids: Vec<Uuid> = {
        let mut v = Vec::new();
        for n in 0..4 {
            v.push(npcs::insert(&pool, &new_npc(n)).await.unwrap().id);
        }
        v
    };
    assert_eq!(npcs::counts(&pool).await.unwrap(), (4, 2));
    let mut row = npcs::require(&pool, ids[1]).await.unwrap();
    row.planet = Some("tarsis_3".into());
    row.notes = Some("n".into());
    let row = npcs::save(&pool, &row).await.unwrap();
    assert_eq!(row.planet.as_deref(), Some("tarsis_3"));
    assert!(npcs::display_name_taken(&pool, "test n1").await.unwrap());
    let picked = npcs::pick_for_toggle(&pool, true, 1).await.unwrap();
    assert_eq!(picked, [ids[1]], "the oldest disabled first");
    assert_eq!(npcs::set_enabled(&pool, &picked, true).await.unwrap(), picked);
    npcs::touch_seen(&pool, ids[0]).await.unwrap();
    assert!(npcs::require(&pool, ids[0]).await.unwrap().last_seen_at.is_some());
    let (found, total) = npcs::list(&pool, &npcs::NpcFilter { q: Some("N3".into()), ..Default::default() }).await.unwrap();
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
