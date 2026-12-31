//! The studio's side of the API (behaviours): the behaviours it edits (dialogues, minds, definitions,
//! templates), their history, tries and catalogs. Part of the client's API (`super`).

use super::proposals::{self, may_publish, seen, Who};
use super::*;
use crate::client::store::By;
use std::collections::HashSet;

// ─── The studio: behaviours (`client::content`) ──────────────────────────────

pub(super) fn studio(_: Api) -> Router<Api> {
    Router::new()
        .route("/api/content/{kind}", get(content_list))
        .route("/api/content/{kind}/import", post(content_import))
        .route("/api/content/{kind}/{name}", get(content_get).put(content_save).delete(content_delete))
        .route("/api/content/{kind}/{name}/history", get(content_history))
        .route("/api/content/{kind}/{name}/restore", post(content_restore))
        .route("/api/content/{kind}/{name}/export", get(content_export))
        .route("/api/proposals", get(proposals::list))
        .route("/api/proposals/publish", post(proposals::publish))
        .route("/api/proposals/return", post(proposals::send_back))
        .route("/api/proposals/withdraw", post(proposals::withdraw))
        .route("/api/dialogues/try", post(dialogue_try))
        .route("/api/dialogues/translate", post(dialogue_translate))
        .route("/api/dialogues/translations", post(dialogue_translations))
        .route("/api/minds/try", post(mind_try))
        .route("/api/minds/catalog", get(mind_catalog))
        .route("/api/definitions/catalog", get(definition_catalog))
        .route("/api/live", get(live))
        .route("/api/live/ticket", post(live_ticket))
        .route("/api/settings/forget", post(forget_settings))
}

/// Who names `name` (a dialogue or a mind): the definitions and minds in play.
pub(super) fn used_by(api: &Api, kind: Kind, name: &str) -> Vec<String> {
    let mut by: Vec<String> = Vec::new();
    match kind {
        Kind::Dialogue => {
            by.extend(
                api.defs()
                    .iter()
                    .filter(|d| d.dialogues.iter().any(|x| x == name))
                    .map(|d| format!("definition {}", d.name)),
            );
            by.extend(
                api.shared
                    .minds
                    .read()
                    .unwrap()
                    .iter()
                    .filter(|(_, m)| m.dialogues.iter().any(|x| x == name))
                    .map(|(n, _)| format!("mind {n}")),
            );
            let portraits = api.shared.board.portraits.read().unwrap();
            let naming = portraits.iter().filter(|(_, p)| p.dialogues.iter().any(|x| x == name));
            by.extend(naming.map(|(n, _)| format!("portrait {n}")));
        }
        Kind::Mind => {
            by.extend(
                api.defs().iter().filter(|d| d.mind.as_deref() == Some(name)).map(|d| format!("definition {}", d.name)),
            );
            if api.shared.roles.is_some() && ["villager", "storekeeper"].contains(&name) {
                by.push(format!("role {name}"));
            }
        }
        Kind::Definition | Kind::Template | Kind::Portrait => {}
    }
    by
}

/// What a behaviour names must be there: a definition's mind and dialogues, a mind's dialogues.
pub(super) fn references(
    api: &Api,
    kind: Kind,
    yaml: &str,
    minds: &HashSet<String>,
    proposed: &HashSet<String>,
) -> Result<()> {
    let (mind, dialogues) = match kind {
        Kind::Definition => {
            let d = Definition::parse(yaml)?;
            (d.mind, d.dialogues)
        }
        Kind::Portrait => (None, crate::client::portrait::Portrait::parse(yaml)?.dialogues),
        Kind::Mind => (None, crate::mind::Mind::parse(yaml)?.dialogues),
        // A template holds its own mind and dialogues.
        Kind::Dialogue | Kind::Template => return Ok(()),
    };
    if let Some(m) = mind.filter(|m| !minds.contains(m) && !api.shared.minds.read().unwrap().contains_key(m)) {
        return Err(NpcError::BadRequest(format!("no mind '{m}' in this client")));
    }
    let all = api.shared.dialogues.read().unwrap();
    match dialogues.iter().find(|d| !all.contains_key(*d) && !proposed.contains(*d)) {
        Some(d) => Err(NpcError::BadRequest(format!("no dialogue '{d}' in this client"))),
        None => Ok(()),
    }
}

pub(super) async fn content_list(State(api): State<Api>, Path(kind): Path<String>) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let own = api.shared.store.latest(kind.key()).await?;
    let templates = content::templates(&api.cfg, kind);
    let mut names: Vec<String> =
        templates.iter().map(|(n, _)| n.clone()).chain(own.iter().map(|v| v.name.clone())).collect();
    // What this narrator proposes is theirs to go on with, in use or not.
    let mine_proposed = proposals::own_of(&api, kind).await?;
    names.extend(mine_proposed.iter().map(|p| p.name.clone()));
    names.sort();
    names.dedup();
    let items: Vec<Value> = names
        .into_iter()
        .map(|n| {
            let mine = own.iter().find(|v| v.name == n);
            let template = templates.iter().any(|(t, _)| *t == n);
            let deleted = mine.is_some_and(|v| v.yaml.is_none());
            let at = |t: time::OffsetDateTime| t.format(&time::format_description::well_known::Rfc3339).ok();
            let proposed = mine_proposed.iter().find(|p| p.name == n);
            let kept = mine.filter(|_| !deleted).map(|v| json!({ "version": v.version, "at": at(v.at) }));
            json!({
                "name": n,
                "template": template,
                "proposed": proposed.is_some(),
                "own": kept.or_else(|| proposed.map(|p| json!({ "version": 0, "at": at(p.at) }))),
                "usedBy": used_by(&api, kind, &n),
            })
        })
        .filter(|v| v["template"] == json!(true) || !v["own"].is_null())
        .collect();
    Ok(Json(json!({ "kind": kind, "items": items })))
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct VersionQuery {
    pub(super) version: Option<i64>,
}

/// Its text (and, for a dialogue, its form for the canvas): the owner's
/// version, else its template.
pub(super) async fn content_get(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Query(q): Query<VersionQuery>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let proposal = match q.version {
        None => proposals::own(&api, kind, &name).await?,
        Some(_) => None,
    };
    let own = api.shared.store.version(kind.key(), &name, q.version).await?.filter(|v| v.yaml.is_some());
    let template = content::templates(&api.cfg, kind).into_iter().find(|(n, _)| *n == name).map(|(_, y)| y);
    let (yaml, version, from) = match (&own, &template) {
        // Theirs, from the version it was written from: a newer one is told when they save again.
        _ if proposal.is_some() => {
            let p = proposal.as_ref().expect("just seen");
            (p.yaml.clone(), Some(p.base).filter(|b| *b > 0), "own")
        }
        (Some(v), _) => (v.yaml.clone().unwrap_or_default(), Some(v.version), "own"),
        (None, Some(t)) if q.version.is_none() => (t.clone(), None, "template"),
        _ => return Err(NpcError::NotFound(format!("{} '{name}'", kind.key()))),
    };
    let yaml = seen(kind, yaml);
    // The form the studio edits: a dialogue as the client writes it; a mind or
    // a definition as its YAML tree.
    let form = match kind {
        Kind::Dialogue => serde_yaml::from_str::<crate::dialogue::DialogueFile>(&yaml).ok().map(|f| json!(f)),
        _ => serde_yaml::from_str::<Value>(&yaml).ok(),
    };
    Ok(Json(
        json!({ "kind": kind, "name": name, "from": from, "version": version, "template": template.is_some(), "yaml": yaml, "form": form,
                "proposal": proposal.map(|p| json!({ "comment": p.comment })) }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SaveBody {
    /// The text…
    #[serde(default)]
    yaml: Option<String>,
    /// …or its form, as the studio edits it.
    #[serde(default)]
    form: Option<Value>,
    #[serde(default)]
    note: Option<String>,
    /// The version it was changed from (0: none of the owner's); absent, not checked.
    #[serde(default)]
    base: Option<i64>,
}

/// A form back to YAML: a dialogue through its own type (its fields in their
/// order), anything else as the tree it is.
pub(super) fn form_to_yaml(kind: Kind, form: Value) -> Result<String> {
    Ok(match kind {
        Kind::Dialogue => {
            let f: crate::dialogue::DialogueFile =
                serde_json::from_value(form).map_err(|e| NpcError::BadRequest(format!("not a dialogue: {e}")))?;
            serde_yaml::to_string(&f)?
        }
        _ => serde_yaml::to_string(&form)?,
    })
}

pub(super) async fn save(api: &Api, kind: Kind, name: &str, yaml: &str, note: Option<&str>) -> Result<i64> {
    save_over(api, kind, name, yaml, note, None).await
}

/// The same over the version its author had read (`base`, 0 for none): refused when another came in meanwhile. From who
/// does not publish, it is kept as a proposal.
async fn save_over(
    api: &Api,
    kind: Kind,
    name: &str,
    yaml: &str,
    note: Option<&str>,
    base: Option<i64>,
) -> Result<i64> {
    let who = Who::now();
    let yaml = proposals::with_backstage(api, kind, name, yaml).await?;
    if who.publishes {
        return save_by(api, kind, name, &yaml, note, By { author: who.name, base }).await;
    }
    check(api, kind, name, &yaml).await?;
    proposals::propose(api, kind, name, &yaml, note, base).await
}

/// Whether it may be kept: well written, and what it names is there (or proposed by the same author).
async fn check(api: &Api, kind: Kind, name: &str, yaml: &str) -> Result<()> {
    if yaml.len() > crate::dialogue::MAX_BYTES {
        return Err(NpcError::BadRequest(format!("larger than {} bytes", crate::dialogue::MAX_BYTES)));
    }
    content::check(kind, name, yaml)?;
    let minds = proposals::proposed_names(api, Kind::Mind).await?;
    let dialogues = proposals::proposed_names(api, Kind::Dialogue).await?;
    references(api, kind, yaml, &minds, &dialogues)?;
    if kind == Kind::Definition {
        // Its name in game is one NPC's name: two characters cannot share it.
        let d = Definition::parse_as(yaml, name)?;
        if d.npc.is_none() && api.defs().iter().any(|o| o.npc.is_none() && o.key() != name && o.name == d.name) {
            return Err(NpcError::Conflict(format!("another character is already named '{}'", d.name)));
        }
    }
    Ok(())
}

/// In use from now on, by `by`.
pub(super) async fn save_by(api: &Api, kind: Kind, name: &str, yaml: &str, note: Option<&str>, by: By) -> Result<i64> {
    check(api, kind, name, yaml).await?;
    let note = note.map(|n| n.chars().take(200).collect::<String>());
    let version = api.shared.store.save_version_by(kind.key(), name, Some(yaml), note.as_deref(), &by).await?;
    content::apply(&api.shared, &api.cfg, kind, name, Some(yaml))?;
    if kind == Kind::Definition {
        // Its NPCs are declared and played at once, not at the next round.
        api.shared.board.wake.notify_one();
    }
    info!(kind = kind.key(), %name, version, "behaviour saved");
    Ok(version)
}

/// A new version, checked first: an invalid one is never kept nor played.
pub(super) async fn content_save(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Json(b): Json<SaveBody>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let yaml = match (b.yaml, b.form) {
        (Some(y), None) => y,
        (None, Some(f)) => form_to_yaml(kind, f)?,
        _ => return Err(NpcError::BadRequest("`yaml` or `form`".into())),
    };
    let version = save_over(&api, kind, &name, &yaml, b.note.as_deref(), b.base).await?;
    Ok(Json(json!({ "name": name, "version": version, "proposed": !Who::now().publishes })))
}

/// The owner's version goes (its history stays); its template, if any, is back.
pub(super) async fn content_delete(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    may_publish()?;
    let kind = Kind::parse(&kind)?;
    let own = api.shared.store.version(kind.key(), &name, None).await?.filter(|v| v.yaml.is_some());
    if own.is_none() {
        return Err(NpcError::NotFound(format!("{} '{name}' of yours", kind.key())));
    }
    let template = content::templates(&api.cfg, kind).iter().any(|(n, _)| *n == name);
    let users = used_by(&api, kind, &name);
    if !template && !users.is_empty() {
        return Err(NpcError::Conflict(format!("still used by: {}", users.join(", "))));
    }
    api.shared
        .store
        .save_version_by(kind.key(), &name, None, Some("deleted"), &By { author: Who::now().name, base: None })
        .await?;
    content::apply(&api.shared, &api.cfg, kind, &name, None)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn content_history(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let items: Vec<Value> = api
        .shared
        .store
        .history(kind.key(), &name)
        .await?
        .into_iter()
        .map(|v| json!({ "version": v.version, "at": v.at.format(&time::format_description::well_known::Rfc3339).ok(), "note": v.note, "author": v.author, "deleted": v.yaml.is_none() }))
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RestoreBody {
    version: i64,
}

/// An old version comes back, as a new one.
pub(super) async fn content_restore(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Json(b): Json<RestoreBody>,
) -> Result<Json<Value>> {
    may_publish()?;
    let kind = Kind::parse(&kind)?;
    let old = api
        .shared
        .store
        .version(kind.key(), &name, Some(b.version))
        .await?
        .and_then(|v| v.yaml)
        .ok_or_else(|| NpcError::NotFound(format!("version {} of '{name}'", b.version)))?;
    let version = save(&api, kind, &name, &old, Some(&format!("version {} restored", b.version))).await?;
    Ok(Json(json!({ "name": name, "version": version })))
}

/// The YAML, as a file to share.
pub(super) async fn content_export(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
) -> Result<Response> {
    let Json(v) = content_get(State(api), Path((kind.clone(), name.clone())), Query(VersionQuery::default())).await?;
    let yaml = v["yaml"].as_str().unwrap_or_default().to_string();
    Response::builder()
        .header(header::CONTENT_TYPE, "application/yaml; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}-{name}.yaml\"", Kind::parse(&kind)?.key()),
        )
        .body(axum::body::Body::from(yaml))
        .map_err(|e| NpcError::Config(e.to_string()))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportContent {
    yaml: String,
    /// A mind's or a definition's name; a dialogue's is its id.
    #[serde(default)]
    name: Option<String>,
}

/// A behaviour someone shared: kept as a new version of the owner's.
pub(super) async fn content_import(
    State(api): State<Api>,
    Path(kind): Path<String>,
    Json(b): Json<ImportContent>,
) -> Result<(StatusCode, Json<Value>)> {
    let kind = Kind::parse(&kind)?;
    let name = match (kind, b.name) {
        (_, Some(n)) => n,
        (Kind::Dialogue, None) => crate::dialogue::Dialogue::parse(&b.yaml)?.id,
        (Kind::Definition, None) => Definition::parse(&b.yaml)?.name.replace(' ', "_"),
        (Kind::Mind | Kind::Template | Kind::Portrait, None) => {
            return Err(NpcError::BadRequest(format!("a {} needs a `name`", kind.key())))
        }
    };
    let version = save(&api, kind, &name, &b.yaml, Some("imported")).await?;
    Ok((StatusCode::CREATED, Json(json!({ "name": name, "version": version }))))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TryLine {
    text: String,
    /// When words do not tell: the meaning the model would pick (an index
    /// among `intents`); absent, as without a model.
    #[serde(default)]
    pick: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TryBody {
    dialogue: crate::dialogue::DialogueFile,
    lines: Vec<TryLine>,
    /// The NPC's facts the conditions read (`need.hunger`, `has.quete`…).
    #[serde(default)]
    facts: std::collections::HashMap<String, f64>,
}

/// Play a dialogue with lines a player would type, without the game: what the
/// NPC says (or the brief its model gets), the facts set, where it ends.
pub(super) async fn dialogue_try(Json(b): Json<TryBody>) -> Result<Json<Value>> {
    use crate::dialogue::{Dialogues, Line, Outcome};
    if b.lines.len() > 50 {
        return Err(NpcError::BadRequest("at most 50 lines".into()));
    }
    let d = crate::dialogue::Dialogue::from_file(b.dialogue)?;
    let mut talks = Dialogues::new(vec![d]);
    let mut facts = b.facts;
    let now = std::time::Instant::now();
    let mut out = Vec::new();
    for l in &b.lines {
        let mut outcome = talks.heard("joueur", &l.text, now, &facts);
        let mut intents = None;
        if let Outcome::Ask { intents: i } = &outcome {
            intents = Some(i.clone());
            outcome = talks.resolve("joueur", l.pick.filter(|p| *p < i.len()), now);
        }
        let step = match outcome {
            Outcome::None => json!({ "player": l.text, "intents": intents, "npc": null }),
            Outcome::Reply { node, line, effects, ended, .. } => {
                for (k, v) in &effects {
                    let n = v.as_f64().or_else(|| v.as_bool().map(|b| if b { 1.0 } else { 0.0 })).unwrap_or(1.0);
                    facts.insert(k.clone(), n);
                }
                let (say, brief) = match line {
                    Line::Exact(s) => (Some(s), None),
                    Line::Brief { brief, facts, fallback } => {
                        (fallback, Some(json!({ "brief": brief, "facts": facts })))
                    }
                };
                json!({
                    "player": l.text,
                    "intents": intents,
                    "npc": { "node": node, "say": say, "brief": brief, "ended": ended },
                    "effects": effects.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<String, Value>>(),
                })
            }
            Outcome::Ask { .. } => json!({ "player": l.text, "intents": intents, "npc": null }),
        };
        out.push(step);
    }
    Ok(Json(json!({ "steps": out, "facts": facts })))
}

/// Forget the kept gateway and key (`npc-client.env`), then stop: started again, the
/// client asks for them in its studio.
pub(super) async fn forget_settings() -> Result<Json<Value>> {
    let path = std::path::Path::new(SETTINGS_FILE);
    let was = path.exists();
    if was {
        std::fs::remove_file(path).map_err(|e| NpcError::Config(format!("{SETTINGS_FILE}: {e}")))?;
    }
    info!(forgotten = was, "gateway and key forgotten; the client stops");
    tokio::spawn(async {
        // The answer reaches the page first.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        std::process::exit(0);
    });
    Ok(Json(json!({ "forgotten": was, "stopping": true })))
}

/// A ticket for the live view's address (`/api/live?ticket=…`), used once within 30 s.
pub(super) async fn live_ticket(State(api): State<Api>) -> Json<Value> {
    Json(json!({ "ticket": api.tickets.issue(), "expiresIn": TICKET_TTL.as_secs() }))
}

/// What the Hub shows, every second (server-sent events).
pub(super) async fn live(
    State(api): State<Api>,
) -> axum::response::sse::Sse<
    impl futures_util::Stream<Item = std::result::Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    let stream = futures_util::stream::unfold(api, |api| async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let data = match list(State(api.clone())).await {
            Ok(Json(v)) => v,
            Err(e) => json!({ "error": e.to_string() }),
        };
        Some((Ok(Event::default().event("npcs").data(data.to_string())), api))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MindTry {
    /// The mind: saved (`name`), or as being edited (`form` or `yaml`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    form: Option<Value>,
    #[serde(default)]
    yaml: Option<String>,
    /// The situation: `need.hunger`, `trait.sociable`, `nearby.npc`, `hour`…
    #[serde(default)]
    inputs: std::collections::HashMap<String, f64>,
    /// What happens, for its rules: `{ hears: "…" }`, `{ meets: player | npc }`.
    #[serde(default)]
    event: Option<crate::mind::bench::Event>,
}

/// In this situation, how each goal scores and why, which one wins, the plan.
pub(super) async fn mind_try(State(api): State<Api>, Json(b): Json<MindTry>) -> Result<Json<Value>> {
    let yaml = match (b.form, b.yaml, b.name) {
        (Some(f), _, _) => form_to_yaml(Kind::Mind, f)?,
        (None, Some(y), _) => y,
        (None, None, Some(n)) => {
            let Json(v) = content_get(State(api), Path(("minds".into(), n)), Query(VersionQuery::default())).await?;
            v["yaml"].as_str().unwrap_or_default().to_string()
        }
        _ => return Err(NpcError::BadRequest("`name`, `form` or `yaml`".into())),
    };
    let mind = crate::mind::Mind::parse(&yaml)?;
    Ok(Json(json!(crate::mind::bench::run_with(&mind, &b.inputs, &b.event.unwrap_or_default()))))
}

/// What a mind may be made of, for the studio's lists.
pub(super) async fn mind_catalog(State(api): State<Api>) -> Json<Value> {
    let spec = crate::npc::spec::NpcSpec::bare("", "");
    let actions: Vec<&str> = crate::actions::ActionRegistry::catalogue(&spec, None).iter().map(|a| a.name()).collect();
    let mut dialogues: Vec<String> = api.shared.dialogues.read().unwrap().keys().cloned().collect();
    // A narrator's own proposals may be named too.
    dialogues.extend(proposals::proposed_names(&api, Kind::Dialogue).await.unwrap_or_default());
    dialogues.sort();
    dialogues.dedup();
    Json(json!({
        // Ids only: the studio words them in its language (`input.<prefix>`).
        "inputs": [
            { "prefix": "need", "named": true },
            { "prefix": "trait", "named": true },
            { "prefix": "nearby", "named": true, "names": ["npc", "player"] },
            { "prefix": "alarm", "named": true, "names": crate::world::alarm::FACTS },
            { "prefix": "invited", "named": false },
            { "prefix": "hour", "named": false },
            { "prefix": "shift", "named": true, "names": ["work", "off"] },
            { "prefix": "at", "named": true },
            { "prefix": "role", "named": true },
            { "prefix": "has", "named": true },
            { "prefix": "want", "named": true },
            { "prefix": "money", "named": false },
            { "prefix": "owns", "named": true },
        ],
        "curves": ["bool", "not", "linear", "inverse", "logistic", "threshold"],
        "primitives": ["walk_to", "wait", "stroll", "meet", "chat", "action", "routine", "achieve"],
        "actions": actions,
        "dialogues": dialogues,
    }))
}

/// What a definition may be made of, for the studio's lists. The model
/// servers are named, never their keys.
pub(super) async fn definition_catalog(State(api): State<Api>) -> Json<Value> {
    let mut minds: Vec<String> = api.shared.minds.read().unwrap().keys().cloned().collect();
    let mut dialogues: Vec<String> = api.shared.dialogues.read().unwrap().keys().cloned().collect();
    // A narrator's own proposals may be named too.
    minds.extend(proposals::proposed_names(&api, Kind::Mind).await.unwrap_or_default());
    dialogues.extend(proposals::proposed_names(&api, Kind::Dialogue).await.unwrap_or_default());
    for names in [&mut minds, &mut dialogues] {
        names.sort();
        names.dedup();
    }
    let mut places: Vec<&str> = crate::llm::geography::place_names().collect();
    places.sort();
    places.dedup();
    let llm = api.shared.board.llm.read().unwrap().clone();
    Json(json!({
        "actions": crate::client::definition::ACTIONS,
        // Those a definition may name: no driving, no economy (`definition`).
        "tools": crate::llm::ToolKind::ALL
            .iter()
            .filter(|t| !crate::llm::ToolKind::VEHICLE.contains(t) && !crate::client::definition::RESERVED_TOOLS.contains(&t.name()))
            .map(|t| t.name())
            .collect::<Vec<_>>(),
        "places": places,
        "minds": minds,
        "dialogues": dialogues,
        "model": {
            "enabled": llm.enabled,
            "default": llm.default_model,
            "providers": std::iter::once(crate::llm::DEFAULT_PROVIDER.to_string()).chain(llm.providers.keys().cloned()).collect::<Vec<_>>(),
        },
        // Each grid letter's activity id: the studio words it (`activity.<id>`).
        "scheduleLetters": { "T": "work", ".": "off" },
        // Lists and bounds the studio would otherwise copy: the client's are the ones in force.
        "emotes": crate::gateway::act::EMOTES,
        "barkOccasions": crate::dialogue::BARK_OCCASIONS,
        "benchFamilies": super::BENCH_FAMILIES,
        "benchMax": super::BENCH_MAX,
        "affinity": {
            "dayCap": crate::mind::affinity::DAY_CAP,
            "feelings": crate::mind::affinity::FEELINGS.iter().map(|(up_to, id, _)| json!({ "upTo": up_to, "id": id })).collect::<Vec<_>>(),
        },
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TranslateBody {
    /// The dialogue as it is on the screen, with the translations it already has.
    dialogue: crate::dialogue::DialogueFile,
    /// The language to translate into (`en`, `English`, `español`).
    language: String,
}

/// Translate a dialogue into a language, cold: what is missing or stale of it, as a draft for the author to
/// read. Nothing is kept: the studio puts the answer in the file and saves it like any edit; it is played
/// only once marked `reviewed`.
pub(super) async fn dialogue_translate(State(api): State<Api>, Json(b): Json<TranslateBody>) -> Result<Json<Value>> {
    let mut settings = api.shared.board.llm.read().unwrap().clone();
    // A translation takes as long as it takes (minutes for a large tree): nobody is waiting in game.
    settings.timeout = settings.timeout.max(std::time::Duration::from_secs(300));
    let Some(runtime) = crate::llm::LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()) else {
        return Err(NpcError::Conflict("no language model is on: turn one on in Settings".into()));
    };
    if settings.default_model.is_empty() {
        return Err(NpcError::Conflict("no model named: name one in Settings".into()));
    }
    let late = crate::dialogue::translate::stale(&b.dialogue, b.language.trim()).len();
    let started = std::time::Instant::now();
    let tr = crate::dialogue::translate::translate(
        runtime.backend.as_ref(),
        &settings.default_model,
        None,
        settings.timeout,
        &b.dialogue,
        &b.language,
    )
    .await?;
    Ok(Json(json!({
        "language": b.language.trim(),
        "translation": tr,
        "translated": late,
        "model": settings.default_model,
        "latencyMs": started.elapsed().as_millis() as u64,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TranslationsBody {
    dialogue: crate::dialogue::DialogueFile,
}

/// The translations of a dialogue as an author reads them: per language, each text with its source and
/// whether it is still made from it.
pub(super) async fn dialogue_translations(Json(b): Json<TranslationsBody>) -> Result<Json<Value>> {
    Ok(Json(json!({ "languages": crate::dialogue::translate::review(&b.dialogue) })))
}
