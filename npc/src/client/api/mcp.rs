//! The client as an MCP server (Model Context Protocol): its owner's AI
//! assistant (Claude, Cursor…) manages the NPCs and writes their behaviours
//! with the tools the studio uses, under the same checks. Streamable HTTP on
//! `/mcp` (JSON answers, no session), behind the API's protection; for an
//! assistant that only starts commands, `npc-client mcp` bridges stdio to it.
//!
//! The formats' documentation is given as resources, so the assistant writes
//! valid YAML; a behaviour it saves is checked, and refused with the reason.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{Api, MemoryQuery, VersionQuery};

/// Versions of the protocol this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const INSTRUCTIONS: &str = "This server is one NPC client of the DyingStar game: the non-player \
characters it plays, and the behaviours it plays them with. Its owner usually speaks French: \
write the NPCs' lines in French. To write a dialogue, read the resource npc://docs/dialogues \
first, start from an existing one (list_behaviours, get_behaviour), save it with \
save_behaviour (it is checked; an invalid one is refused with the reason, fix and save again), \
then play it with try_dialogue. A mind (npc://docs/minds) is tried the same way with try_mind: \
set a situation (and an event for its rules), see which goal wins and why. Saving keeps a new version: restore_behaviour brings an old one \
back. Ask before release_npc: it deletes an NPC for good.";

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/mcp", post(rpc).get(no_stream))
}

/// No server-initiated stream: answers come with each request.
async fn no_stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

fn ok(id: &Value, result: Value) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

fn fail(id: &Value, code: i64, message: impl Into<String>) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })).into_response()
}

async fn rpc(State(api): State<Api>, Json(req): Json<Value>) -> Response {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        return fail(&id, -32600, "a JSON-RPC request is expected");
    };
    // A notification (no id) is acknowledged, nothing more.
    if req.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let params = req.get("params").cloned().unwrap_or(json!({}));
    match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            ok(
                &id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false }, "resources": { "listChanged": false } },
                    "serverInfo": { "name": "npc-client", "title": "DyingStar NPC client", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => ok(&id, json!({})),
        "tools/list" => ok(&id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if !tools().iter().any(|t| t["name"] == name) {
                return fail(&id, -32602, format!("unknown tool '{name}'"));
            }
            // A tool that fails says why, for the assistant to correct itself.
            let result = match call(&api, name, args).await {
                Ok(v) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                    "structuredContent": if v.is_object() { v.clone() } else { json!({ "result": v }) },
                    "isError": false,
                }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            };
            ok(&id, result)
        }
        "resources/list" => ok(
            &id,
            json!({ "resources": RESOURCES.iter().map(|r| json!({
            "uri": r.0, "name": r.1, "title": r.2, "mimeType": "text/markdown",
        })).collect::<Vec<_>>() }),
        ),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or_default();
            match RESOURCES.iter().find(|r| r.0 == uri) {
                Some(r) => ok(&id, json!({ "contents": [{ "uri": r.0, "mimeType": "text/markdown", "text": r.3 }] })),
                None => fail(&id, -32002, format!("unknown resource '{uri}'")),
            }
        }
        _ => fail(&id, -32601, format!("unknown method '{method}'")),
    }
}

/// `(uri, name, title, text)`: how its behaviours are written.
const RESOURCES: [(&str, &str, &str, &str); 3] = [
    (
        "npc://docs/dialogues",
        "dialogues",
        "Dialogue trees: format and rules",
        include_str!("../../../docs/NPC_DIALOGUES.md"),
    ),
    (
        "npc://docs/minds",
        "minds",
        "Minds: needs, character, goals, tasks",
        include_str!("../../../docs/NPC_CERVEAU.md"),
    ),
    (
        "npc://docs/client",
        "client",
        "The NPC client: definitions, roles, models",
        include_str!("../../../docs/NPC_CLIENT.md"),
    ),
];

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str], annotations: Value) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": annotations,
    })
}

fn tools() -> Vec<Value> {
    let read = json!({ "readOnlyHint": true });
    let write = json!({ "readOnlyHint": false, "destructiveHint": false });
    let id = json!({ "type": "string", "description": "The NPC's id (uuid), from list_npcs" });
    let kind = json!({ "type": "string", "enum": ["dialogues", "minds", "definitions"] });
    let name = json!({ "type": "string", "description": "Letters, digits, '_' or '-'; a dialogue's name is its id" });
    vec![
        tool("client_status", "Client status", "The gateway connection, how many NPCs it holds and may hold, its model.", json!({}), &[], read.clone()),
        tool("list_npcs", "List NPCs", "Its NPCs: in game or not, paused, role, what each does now and wants.", json!({}), &[], read.clone()),
        tool("get_npc", "One NPC", "One NPC with its needs, promises, mind (goal, feelings) and what it knows from the game's services.", json!({ "id": id }), &["id"], read.clone()),
        tool(
            "declare_npc",
            "Create an NPC",
            "Create a new NPC for this client, within its token's limit. Names: letters, spaces, hyphens, apostrophes, unique in the game; both absent: generated. `definition`: one of list_behaviours(definitions) without `npc`; absent, it gets a role (villager, storekeeper) if the client has role templates.",
            json!({ "first_name": { "type": "string" }, "last_name": { "type": "string" }, "definition": { "type": "string" } }),
            &[],
            write.clone(),
        ),
        tool("pause_npc", "Pause an NPC", "Out of game until resumed.", json!({ "id": id }), &["id"], write.clone()),
        tool("resume_npc", "Resume an NPC", "Back in game at the next round.", json!({ "id": id }), &["id"], write.clone()),
        tool(
            "release_npc",
            "Delete an NPC",
            "Delete an NPC for good: its account and its memory. Ask the owner first.",
            json!({ "id": id }),
            &["id"],
            json!({ "readOnlyHint": false, "destructiveHint": true }),
        ),
        tool(
            "read_memories",
            "Read an NPC's memory",
            "What an NPC remembers, newest first; `filter` narrows it to notes containing it.",
            json!({ "id": id, "filter": { "type": "string" }, "page": { "type": "string" } }),
            &["id"],
            read.clone(),
        ),
        tool("list_behaviours", "List behaviours", "Dialogues, minds or definitions: shipped templates, the owner's own, who uses each.", json!({ "kind": kind }), &["kind"], read.clone()),
        tool(
            "get_behaviour",
            "Read a behaviour",
            "Its YAML (the owner's version, else its template); an older version with `version`.",
            json!({ "kind": kind, "name": name, "version": { "type": "integer" } }),
            &["kind", "name"],
            read.clone(),
        ),
        tool(
            "save_behaviour",
            "Save a behaviour",
            "Keep a new version of a dialogue, mind or definition, written in YAML (see the npc://docs resources). It is checked first: an invalid one is refused with the reason. A dialogue reaches the NPCs in game that have it at once; a mind or a definition, at an NPC's next session.",
            json!({ "kind": kind, "name": name, "yaml": { "type": "string" }, "note": { "type": "string", "description": "What changed, shown in the history" } }),
            &["kind", "name", "yaml"],
            write.clone(),
        ),
        tool("behaviour_history", "Versions of a behaviour", "Its versions, newest first.", json!({ "kind": kind, "name": name }), &["kind", "name"], read.clone()),
        tool(
            "restore_behaviour",
            "Restore a version",
            "Bring an old version back, as a new one.",
            json!({ "kind": kind, "name": name, "version": { "type": "integer" } }),
            &["kind", "name", "version"],
            write,
        ),
        tool(
            "try_dialogue",
            "Try a dialogue",
            "Play a dialogue (a saved one by `name`, or `yaml` not saved yet) with lines a player would type, without the game: what the NPC says, or the brief its model would phrase, and where it ends.",
            json!({
                "name": { "type": "string" },
                "yaml": { "type": "string" },
                "lines": { "type": "array", "items": { "type": "string" }, "maxItems": 50 },
            }),
            &["lines"],
            read.clone(),
        ),
        tool(
            "try_mind",
            "Try a mind",
            "In a situation (inputs such as need.hunger: 80, trait.sociable: 0.9, nearby.npc: 1, invited: 1, hour: 19), how each goal of a mind scores and why, which one wins, and the plan the planner finds. The mind: a saved one by `name`, or `yaml` not saved yet. Unset needs start where the mind says, traits halfway in their range.",
            json!({
                "name": { "type": "string" },
                "yaml": { "type": "string" },
                "inputs": { "type": "object", "additionalProperties": { "type": "number" } },
                "event": {
                    "type": "object",
                    "description": "For its rules: a player says something ({hears: text}) or someone comes near ({meets: player|npc})",
                    "properties": { "hears": { "type": "string" }, "meets": { "type": "string", "enum": ["player", "npc"] } },
                },
            }),
            &[],
            read,
        ),
    ]
}

fn text(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

fn need(args: &Value, key: &str) -> Result<String, String> {
    text(args, key).ok_or_else(|| format!("`{key}` is required"))
}

fn npc_id(args: &Value) -> Result<Uuid, String> {
    need(args, "id")?.parse().map_err(|_| "`id` is an NPC's uuid (list_npcs)".to_string())
}

async fn call(api: &Api, name: &str, args: Value) -> Result<Value, String> {
    let st = || State(api.clone());
    let e = |e: crate::error::NpcError| e.to_string();
    Ok(match name {
        "client_status" => super::status(st()).await.map_err(e)?.0,
        "list_npcs" => super::list(st()).await.map_err(e)?.0,
        "get_npc" => super::one(st(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "declare_npc" => {
            let body = serde_json::from_value(json!({
                "firstName": text(&args, "first_name"),
                "lastName": text(&args, "last_name"),
                "definition": text(&args, "definition"),
            }))
            .map_err(|x| x.to_string())?;
            super::declare(st(), Json(body)).await.map_err(e)?.1 .0
        }
        "pause_npc" => super::pause(st(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "resume_npc" => super::resume(st(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "release_npc" => {
            let id = npc_id(&args)?;
            super::release(st(), Path(id)).await.map_err(e)?;
            json!({ "released": id })
        }
        "read_memories" => {
            let q = MemoryQuery { filter: text(&args, "filter"), page: text(&args, "page") };
            super::memories(st(), Path(npc_id(&args)?), Query(q)).await.map_err(e)?.0
        }
        "list_behaviours" => super::content_list(st(), Path(need(&args, "kind")?)).await.map_err(e)?.0,
        "get_behaviour" => {
            let q = VersionQuery { version: args.get("version").and_then(Value::as_i64) };
            let mut v = super::content_get(st(), Path((need(&args, "kind")?, need(&args, "name")?)), Query(q))
                .await
                .map_err(e)?
                .0;
            // The YAML says it all; the canvas's form would only repeat it.
            if let Some(o) = v.as_object_mut() {
                o.remove("form");
            }
            v
        }
        "save_behaviour" => {
            let body = serde_json::from_value(json!({ "yaml": need(&args, "yaml")?, "note": text(&args, "note") }))
                .map_err(|x| x.to_string())?;
            super::content_save(st(), Path((need(&args, "kind")?, need(&args, "name")?)), Json(body))
                .await
                .map_err(e)?
                .0
        }
        "behaviour_history" => {
            super::content_history(st(), Path((need(&args, "kind")?, need(&args, "name")?))).await.map_err(e)?.0
        }
        "restore_behaviour" => {
            let version = args.get("version").and_then(Value::as_i64).ok_or("`version` is required")?;
            let body = serde_json::from_value(json!({ "version": version })).map_err(|x| x.to_string())?;
            super::content_restore(st(), Path((need(&args, "kind")?, need(&args, "name")?)), Json(body))
                .await
                .map_err(e)?
                .0
        }
        "try_dialogue" => {
            let yaml = match (text(&args, "yaml"), text(&args, "name")) {
                (Some(y), _) => y,
                (None, Some(n)) => {
                    let v = super::content_get(st(), Path(("dialogues".into(), n)), Query(VersionQuery::default()))
                        .await
                        .map_err(e)?
                        .0;
                    v["yaml"].as_str().unwrap_or_default().to_string()
                }
                (None, None) => return Err("`name` or `yaml` is required".into()),
            };
            let dialogue: crate::dialogue::DialogueFile =
                serde_yaml::from_str(&yaml).map_err(|x| format!("not a dialogue: {x}"))?;
            let lines: Vec<Value> = args
                .get("lines")
                .and_then(Value::as_array)
                .ok_or("`lines` is required")?
                .iter()
                .filter_map(Value::as_str)
                .map(|t| json!({ "text": t }))
                .collect();
            let body =
                serde_json::from_value(json!({ "dialogue": dialogue, "lines": lines })).map_err(|x| x.to_string())?;
            super::dialogue_try(Json(body)).await.map_err(e)?.0
        }
        "try_mind" => {
            let body = serde_json::from_value(json!({
                "name": text(&args, "name"),
                "yaml": text(&args, "yaml"),
                "inputs": args.get("inputs").cloned().unwrap_or(json!({})),
                "event": args.get("event").cloned(),
            }))
            .map_err(|x| x.to_string())?;
            super::mind_try(st(), Json(body)).await.map_err(e)?.0
        }
        other => return Err(format!("unknown tool '{other}'")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_described_and_called() {
        let names: Vec<String> = tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names.len(), 15);
        for t in tools() {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(t["description"].as_str().is_some_and(|d| d.len() > 10));
        }
        assert!(tools().iter().any(|t| t["name"] == "release_npc" && t["annotations"]["destructiveHint"] == true));
        // Every tool listed has its branch in `call` (the source names it).
        let src = include_str!("mcp.rs");
        for n in names {
            assert!(src.contains(&format!("\"{n}\" =>")), "{n}");
        }
        assert!(RESOURCES.iter().all(|r| r.3.len() > 500));
    }
}
