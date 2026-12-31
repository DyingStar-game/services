//! The lore as the studio shows it: read only (it is written in `config/lore/`), and what each character knows of it.
//! A secret page is never shown, not even that there is one.

use super::*;
use crate::llm::lore::{load_dir, Bm25Lore, Level, LoreStore, Passage};

/// Passages found for what a player says, at most.
const FOUND: usize = 5;

fn passages(api: &Api) -> Result<Vec<Passage>> {
    let dir = api.shared.board.llm.read().unwrap().lore_dir.clone();
    let Some(dir) = dir else { return Ok(Vec::new()) };
    let all = load_dir(std::path::Path::new(&dir)).map_err(|e| NpcError::Config(e.to_string()))?;
    Ok(all.into_iter().filter(Passage::shippable).collect())
}

fn shown(p: &Passage) -> Value {
    let level = match p.level {
        Level::Public => "public",
        Level::Local => "local",
        Level::Rumeur | Level::Secret => "hearsay",
    };
    json!({ "id": p.id, "level": level, "tags": p.tags, "roles": p.roles, "text": p.text })
}

/// Every page, with the characters who know it.
pub(super) async fn read(State(api): State<Api>) -> Result<Json<Value>> {
    let defs = api.defs();
    let who: Vec<(&str, &str, &[String])> =
        defs.iter().filter_map(|d| Some((d.key(), d.name.as_str(), d.llm.as_ref()?.knowledge.as_slice()))).collect();
    let items: Vec<Value> = passages(&api)?
        .iter()
        .map(|p| {
            let mut v = shown(p);
            let known = who.iter().filter(|(_, _, scope)| p.in_scope(scope));
            v["knownBy"] = known.map(|(key, name, _)| json!({ "key": key, "name": name })).collect();
            v
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    /// What a player would say.
    text: String,
    /// What the character knows (`llm.knowledge`).
    #[serde(default)]
    knowledge: Vec<String>,
}

/// What a character of this knowledge would find to answer it, as in game.
pub(super) async fn search(State(api): State<Api>, Json(b): Json<Asked>) -> Result<Json<Value>> {
    if b.text.chars().count() > 300 {
        return Err(NpcError::BadRequest("text: 300 characters at most".into()));
    }
    let found = Bm25Lore::new(passages(&api)?).search(&b.text, &b.knowledge, FOUND);
    Ok(Json(json!({ "items": found.iter().map(shown).collect::<Vec<_>>() })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::api::proposals::tests::api;

    /// The game's own lore: who knows a page, what a character finds, and no secret page anywhere.
    #[tokio::test]
    async fn the_lore_is_read_with_who_knows_it_and_without_its_secrets() {
        let api = api().await;
        assert_eq!(read(State(api.clone())).await.unwrap().0["items"], json!([]), "no lore: an empty page");
        api.shared.board.llm.write().unwrap().lore_dir = Some("config/lore".into());
        let Json(v) = read(State(api.clone())).await.unwrap();
        let items = v["items"].as_array().unwrap();
        assert!(items.iter().any(|p| p["level"] == "public") && items.iter().any(|p| p["level"] == "local"));
        let secrets: Vec<Passage> =
            load_dir(std::path::Path::new("config/lore")).unwrap().into_iter().filter(|p| !p.shippable()).collect();
        assert!(!secrets.is_empty() && secrets.iter().all(|s| items.iter().all(|p| p["text"] != json!(s.text))));
        // A page for some only is found by who knows its subject.
        let local = items.iter().find(|p| p["level"] == "local" && p["tags"][0].is_string()).unwrap();
        let ask = |knowledge: Value| {
            let b = json!({ "text": local["text"].as_str().unwrap().chars().take(200).collect::<String>(), "knowledge": knowledge });
            search(State(api.clone()), Json(serde_json::from_value(b).unwrap()))
        };
        let holds = |v: Value| v["items"].as_array().unwrap().iter().any(|p| p["id"] == local["id"]);
        assert!(!holds(ask(json!([])).await.unwrap().0));
        assert!(holds(ask(json!([local["tags"][0]])).await.unwrap().0));
    }
}
