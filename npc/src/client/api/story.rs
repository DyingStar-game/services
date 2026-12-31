//! The story as the narration follows it: the secrets of the characters, how many players were told each, and what a
//! lead made known to all (`dialogue::story`).

use std::collections::BTreeMap;

use super::*;
use crate::{
    client::portrait::{Dodge, Portrait},
    dialogue::story::{World, WorldFact},
};

/// A secret, whoever tells it.
#[derive(Default)]
struct Secret {
    say: String,
    about: Vec<String>,
    of: Vec<Value>,
}

fn collect(all: &mut BTreeMap<String, Secret>, dodges: &[Dodge], of: Value) {
    for d in dodges {
        let Some(r) = &d.reveal else { continue };
        let s = all.entry(r.id.clone()).or_default();
        if s.of.is_empty() {
            (s.say, s.about) = (r.say.clone(), d.about.clone());
        }
        s.of.push(of.clone());
    }
}

/// The secrets in use, and what everybody knows.
pub(super) async fn read(State(api): State<Api>) -> Result<Json<Value>> {
    if !proposals::Who::now().narrates {
        return Err(NpcError::Forbidden("narrator role required".into()));
    }
    let mut secrets = BTreeMap::new();
    for d in api.defs().iter() {
        collect(&mut secrets, &d.dodges, json!({ "kind": "definition", "name": d.key(), "title": d.name }));
    }
    let portraits: BTreeMap<String, Arc<Portrait>> =
        api.shared.board.portraits.read().unwrap().iter().map(|(k, p)| (k.clone(), Arc::clone(p))).collect();
    for (name, p) in &portraits {
        let title =
            [&p.of.person, &p.of.title, &p.of.at].into_iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
        collect(&mut secrets, &p.dodges, json!({ "kind": "portrait", "name": name, "title": title }));
    }
    let told = api.shared.store.told_to().await?;
    let world = api.shared.store.world_facts().await?;
    let secrets: Vec<Value> = secrets
        .into_iter()
        .map(|(id, s)| {
            json!({
                "id": id,
                "say": s.say,
                "about": s.about,
                "of": s.of,
                "players": told.get(&id).copied().unwrap_or(0),
                "public": world.iter().any(|f| f.id == id),
            })
        })
        .collect();
    let (journal, now) = (&api.shared.board.journal, crate::clock::unix_s() as i64);
    let names = journal.names.read().unwrap().clone();
    let happened: Vec<Value> = journal
        .recent(now)
        .iter()
        .map(|e| {
            let (fr, en) = e.told(now);
            let village = names.get(&e.village).filter(|n| !n.is_empty()).unwrap_or(&e.village);
            json!({ "village": village, "kind": e.kind, "at": e.at, "fr": fr, "en": en })
        })
        .collect();
    Ok(Json(json!({ "secrets": secrets, "world": world, "journal": happened })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Told {
    text: String,
    about: Vec<String>,
}

/// Kept, and known to all the NPCs in game at once.
pub(super) async fn keep(api: &Api, f: &WorldFact) -> Result<()> {
    f.check()?;
    api.shared.store.keep_world_fact(f, proposals::Who::now().name.as_deref()).await?;
    spread(api).await
}

async fn spread(api: &Api) -> Result<()> {
    let world = Arc::new(World::new(api.shared.store.world_facts().await?));
    *api.shared.board.world.write().unwrap() = world;
    Ok(())
}

/// A lead makes something known to the whole world: a secret found out, an event.
pub(super) async fn tell_all(
    State(api): State<Api>,
    Path(id): Path<String>,
    Json(b): Json<Told>,
) -> Result<Json<Value>> {
    proposals::may_publish()?;
    let f = WorldFact { id, text: b.text.trim().to_string(), about: b.about };
    keep(&api, &f).await?;
    info!(id = %f.id, by = ?proposals::Who::now().name, "known to all");
    Ok(Json(json!(f)))
}

/// Nobody knows it any more, but the players who were told.
pub(super) async fn untell(State(api): State<Api>, Path(id): Path<String>) -> Result<StatusCode> {
    proposals::may_publish()?;
    if !api.shared.store.drop_world_fact(&id).await? {
        return Err(NpcError::NotFound(format!("fact '{id}'")));
    }
    spread(&api).await?;
    Ok(StatusCode::NO_CONTENT)
}
