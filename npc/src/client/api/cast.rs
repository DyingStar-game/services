//! The cast as a whole: characters taken from one client to another (the backup, without what players told them), and
//! characters deleted several at once with their NPCs. What the game makes itself (notables, citizens settled for good)
//! is never touched.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    behaviours::used_by,
    proposals::{may_publish, Who},
    *,
};
use crate::{
    client::{embodiment, settlers, store::By},
    mind::Mind,
};

/// The owner's behaviours in use, by kind.
type Content = std::collections::BTreeMap<String, Vec<(String, String)>>;

/// Of `content`, the characters named `keys` and what they need to play: their minds, and the dialogues of both.
pub(super) fn only(content: &mut Content, keys: &HashSet<&str>) {
    let mut minds = BTreeSet::new();
    let mut dialogues = BTreeSet::new();
    let mut definitions = content.remove(Kind::Definition.key()).unwrap_or_default();
    definitions.retain(|(n, _)| keys.contains(n.as_str()));
    for d in definitions.iter().filter_map(|(_, y)| Definition::parse(y).ok()) {
        minds.extend(d.mind);
        dialogues.extend(d.dialogues);
    }
    let mut kept_minds = content.remove(Kind::Mind.key()).unwrap_or_default();
    kept_minds.retain(|(n, _)| minds.contains(n));
    for m in kept_minds.iter().filter_map(|(_, y)| Mind::parse(y).ok()) {
        dialogues.extend(m.dialogues);
    }
    let mut kept_dialogues = content.remove(Kind::Dialogue.key()).unwrap_or_default();
    kept_dialogues.retain(|(n, _)| dialogues.contains(n));
    content.clear();
    content.insert(Kind::Definition.key().into(), definitions);
    content.insert(Kind::Mind.key().into(), kept_minds);
    content.insert(Kind::Dialogue.key().into(), kept_dialogues);
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeleteCast {
    /// The characters to delete, by key.
    #[serde(default)]
    keys: Vec<String>,
    /// All of the owner's, with the notables' portraits and the NPCs left without a character.
    #[serde(default)]
    everything: bool,
}

/// Delete characters: their definition first (or the client would declare their NPCs again), then the minds and
/// dialogues nothing else names, then every NPC they had in game.
pub(super) async fn delete(State(api): State<Api>, Json(b): Json<DeleteCast>) -> Result<Json<Value>> {
    may_publish()?;
    let store = &api.shared.store;
    let own = |kind: Kind| async move {
        let kept = store.latest(kind.key()).await?;
        Ok::<_, NpcError>(kept.into_iter().filter_map(|v| Some((v.name, v.yaml?))).collect::<HashMap<_, _>>())
    };
    let by = || By { author: Who::now().name, base: None };
    let definitions = own(Kind::Definition).await?;
    let doomed: HashSet<&String> = match b.everything {
        true => definitions.keys().collect(),
        false => definitions.keys().filter(|k| b.keys.contains(k)).collect(),
    };
    if let Some(unknown) = b.keys.iter().find(|k| !definitions.contains_key(*k)) {
        return Err(NpcError::NotFound(format!("character '{unknown}' of yours")));
    }

    // Which NPCs go, as they are played now.
    let before = api.defs();
    let declared: HashMap<Uuid, String> = store.declared().await?.into_iter().collect();
    let mut leaving = Vec::new();
    for n in roster(&api).0 {
        let key = declared.get(&n.id);
        let of_doomed = match crate::client::definition_for(&before, &n, &declared) {
            Some(d) => doomed.iter().any(|k| d.key() == k.as_str()),
            None => key.is_some_and(|key| doomed.contains(key)),
        };
        let game_made =
            key.is_some_and(|k| k.starts_with(settlers::KEY_PREFIX) || k.starts_with(embodiment::KEY_PREFIX));
        let orphan = b.everything
            && !game_made
            && crate::client::definition_for(&before, &n, &declared).is_none()
            && store.assignment(n.id).await?.is_none();
        if of_doomed || orphan {
            leaving.push(n);
        }
    }

    for key in &doomed {
        store.save_version_by(Kind::Definition.key(), key, None, Some("deleted"), &by()).await?;
    }
    let left: Vec<Definition> =
        before.iter().filter(|d| !doomed.iter().any(|k| d.key() == k.as_str())).cloned().collect();
    *api.shared.board.defs.write().unwrap() = Arc::new(left);

    // What the deleted ones named, and nothing else names: characters kept but not in play count too.
    let mut minds = BTreeSet::new();
    let mut dialogues = BTreeSet::new();
    let mut kept_minds = BTreeSet::new();
    let mut kept_dialogues = BTreeSet::new();
    for (key, yaml) in &definitions {
        let Ok(d) = Definition::parse(yaml) else { continue };
        let (m, t) = match doomed.contains(key) {
            true => (&mut minds, &mut dialogues),
            false => (&mut kept_minds, &mut kept_dialogues),
        };
        m.extend(d.mind);
        t.extend(d.dialogues);
    }
    if b.everything {
        for (name, yaml) in own(Kind::Portrait).await? {
            if let Ok(p) = crate::client::portrait::Portrait::parse(&yaml) {
                dialogues.extend(p.dialogues);
            }
            store.save_version_by(Kind::Portrait.key(), &name, None, Some("deleted"), &by()).await?;
            content::apply(&api.shared, &api.cfg, Kind::Portrait, &name, None)?;
        }
    }
    // The dialogues of the minds that may go are candidates too.
    for (name, yaml) in own(Kind::Mind).await? {
        if let (true, Ok(m)) = (minds.contains(&name), Mind::parse(&yaml)) {
            dialogues.extend(m.dialogues);
        }
    }
    // Minds first: a dialogue a deleted mind named is then nobody's.
    for (kind, names, kept) in [(Kind::Mind, minds, kept_minds), (Kind::Dialogue, dialogues, kept_dialogues)] {
        let mine = own(kind).await?;
        let shipped: HashSet<String> = content::templates(&api.cfg, kind).into_iter().map(|(n, _)| n).collect();
        for name in names {
            if !mine.contains_key(&name)
                || shipped.contains(&name)
                || kept.contains(&name)
                || !used_by(&api, kind, &name).is_empty()
            {
                continue;
            }
            store.save_version_by(kind.key(), &name, None, Some("deleted"), &by()).await?;
            content::apply(&api.shared, &api.cfg, kind, &name, None)?;
        }
    }

    let (released, failed) = release_all(&api, leaving).await?;
    api.shared.board.wake.notify_one();
    info!(characters = doomed.len(), npcs = released, "characters deleted");
    Ok(Json(json!({ "characters": doomed.len(), "npcs": released, "failed": failed })))
}

/// Released by one call at most: thousands take minutes, more than one request should last.
const CLEAR_AT_ONCE: usize = 100;

/// The NPCs of before the studio: paused, never declared by this client, played on no character. Neither the game's
/// notables and citizens nor parleurs.
async fn old_npcs(api: &Api) -> Result<Vec<RosterNpc>> {
    let store = &api.shared.store;
    let paused = store.paused().await?;
    let declared: HashMap<Uuid, String> = store.declared().await?.into_iter().collect();
    let defs = api.defs();
    let old = |n: &RosterNpc| {
        paused.contains(&n.id)
            && !declared.contains_key(&n.id)
            && !crate::client::citizen::is_parleur(&n.name)
            && crate::client::definition_for(&defs, n, &declared).is_none()
    };
    Ok(roster(api).0.into_iter().filter(old).collect())
}

/// Delete old NPCs, a batch at a time: asked again while `remaining` is left.
pub(super) async fn clear_old(State(api): State<Api>) -> Result<Json<Value>> {
    may_publish()?;
    let mut old = old_npcs(&api).await?;
    let total = old.len();
    old.truncate(CLEAR_AT_ONCE);
    let (released, failed) = release_all(&api, old).await?;
    info!(released, remaining = total - released, "old NPCs deleted");
    Ok(Json(json!({ "released": released, "remaining": total - released, "failed": failed })))
}

/// Their NPCs, over one channel: how many went, and why the others did not.
async fn release_all(api: &Api, npcs: Vec<RosterNpc>) -> Result<(usize, Vec<Value>)> {
    let mut released = 0;
    let mut failed = Vec::new();
    if npcs.is_empty() {
        return Ok((released, failed));
    }
    let mut m = manage::Manager::open(&api.cfg).await?;
    for n in npcs {
        match m.release(n.id).await {
            Ok(()) => {
                api.shared.store.drop_npc(n.id).await?;
                api.shared.board.roster.lock().unwrap().0.retain(|x| x.id != n.id);
                released += 1;
            }
            Err(e) => failed.push(json!({ "name": n.name, "why": e.to_string() })),
        }
    }
    api.shared.board.wake.notify_one();
    Ok((released, failed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::control::GameClock;

    async fn api() -> Api {
        let shared = Arc::new(Shared {
            store: Arc::new(crate::client::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared,
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        }
    }

    /// `name` says its id; the dialogue `id` of the guide, under another one.
    async fn dialogue(api: &Api, id: &str) {
        let yaml = format!(
            "format_version: 1\nid: {id}\nstart: {{ match: [bonjour], node: a }}\nnodes:\n  a: {{ say: \"Salut !\", end: true }}\n"
        );
        behaviours::save(api, Kind::Dialogue, id, &yaml, None).await.unwrap();
    }

    async fn character(api: &Api, key: &str, name: &str, dialogues: &str) {
        let yaml =
            format!("format_version: 1\nname: {name}\naction_profile: [take_a_walk]\ndialogues: [{dialogues}]\n");
        behaviours::save(api, Kind::Definition, key, &yaml, None).await.unwrap();
        let mut defs = api.defs().to_vec();
        defs.push(Definition::parse_as(&yaml, key).unwrap());
        *api.shared.board.defs.write().unwrap() = Arc::new(defs);
    }

    async fn names(api: &Api, kind: Kind) -> Vec<String> {
        let mut all: Vec<String> = api
            .shared
            .store
            .latest(kind.key())
            .await
            .unwrap()
            .into_iter()
            .filter(|v| v.yaml.is_some())
            .map(|v| v.name)
            .collect();
        all.sort();
        all
    }

    async fn export(api: &Api, keys: Option<&str>) -> Value {
        let q = BackupQuery { memories: Some(false), keys: keys.map(str::to_string) };
        let r = backup(State(api.clone()), Query(q)).await.unwrap();
        serde_json::from_slice(&axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap()).unwrap()
    }

    /// Taken to another client: the characters asked for with what they name, and nothing of what players told them.
    #[tokio::test]
    async fn some_characters_are_exported_with_what_they_name() {
        let api = api().await;
        dialogue(&api, "hers").await;
        dialogue(&api, "his").await;
        character(&api, "zoe", "Zoé Vernier", "hers").await;
        character(&api, "paul", "Paul Roc", "his").await;
        let npc = RosterNpc {
            id: Uuid::new_v4(),
            name: "Zoé Vernier".into(),
            clock: GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 },
            may_play: true,
        };
        api.shared.board.roster.lock().unwrap().0.push(npc);
        let all = export(&api, None).await;
        assert_eq!(all["content"]["definition"].as_array().unwrap().len(), 2);
        assert_eq!(all["npcs"], json!([]));
        let some = export(&api, Some("zoe")).await;
        assert_eq!(some["content"]["definition"][0]["name"], "zoe");
        assert_eq!(some["content"]["definition"].as_array().unwrap().len(), 1);
        assert_eq!(some["content"]["dialogue"][0]["name"], "hers");
        assert_eq!(some["content"]["dialogue"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn deleting_characters_takes_what_only_they_named() {
        let api = api().await;
        for d in ["hers", "shared"] {
            dialogue(&api, d).await;
        }
        character(&api, "zoe", "Zoé Vernier", "hers, shared").await;
        character(&api, "paul", "Paul Roc", "shared").await;
        let ask = |keys: &[&str], everything| {
            let body = DeleteCast { keys: keys.iter().map(|k| k.to_string()).collect(), everything };
            delete(State(api.clone()), Json(body))
        };
        assert!(ask(&["nobody"], false).await.is_err());
        let Json(r) = ask(&["zoe"], false).await.unwrap();
        assert_eq!(r, json!({ "characters": 1, "npcs": 0, "failed": [] }));
        assert_eq!(names(&api, Kind::Definition).await, ["paul"]);
        assert_eq!(names(&api, Kind::Dialogue).await, ["shared"]);
        let Json(r) = ask(&[], true).await.unwrap();
        assert_eq!(r["characters"], 1);
        assert!(names(&api, Kind::Definition).await.is_empty() && names(&api, Kind::Dialogue).await.is_empty());
        assert!(api.defs().is_empty());
    }

    /// Only what was there before the studio: paused, and neither declared here nor a parleur.
    #[tokio::test]
    async fn old_npcs_are_the_paused_ones_of_no_character() {
        let api = api().await;
        let clock = GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 };
        let npc = |name: &str| RosterNpc { id: Uuid::new_v4(), name: name.into(), clock, may_play: true };
        let (old, playing, notable, parleur) = (npc("Old One"), npc("Still Here"), npc("A Mayor"), npc("Parleur A"));
        let all = [old.clone(), playing, notable.clone(), parleur.clone()];
        api.shared.board.roster.lock().unwrap().0.extend(all);
        for n in [&old, &notable, &parleur] {
            api.shared.store.set_paused(n.id, true).await.unwrap();
        }
        api.shared.store.declare(notable.id, &format!("{}x", embodiment::KEY_PREFIX)).await.unwrap();
        assert_eq!(old_npcs(&api).await.unwrap(), [old]);
    }
}
