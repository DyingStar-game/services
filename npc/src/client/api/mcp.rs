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

use std::sync::Arc;

use axum::{
    http::{HeaderMap, HeaderValue},
    Extension,
};

use super::{Api, MemoryQuery, VersionQuery};
use crate::client::operator::{self, Operator};

/// Versions of the protocol this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const INSTRUCTIONS: &str = "This server is one NPC client of the DyingStar game: the non-player \
characters it plays, and the behaviours it plays them with. Its owner usually speaks French: \
write the NPCs' lines in French. To write a dialogue, read the resource npc://docs/dialogues \
first, start from an existing one (list_behaviours, get_behaviour), save it with \
save_behaviour (it is checked; an invalid one is refused with the reason, fix and save again), \
then play it with try_dialogue. A mind (npc://docs/minds) is tried the same way with try_mind: \
set a situation (and an event for its rules), see which goal wins and why. `catalog` lists what \
a mind or a definition may name. Tasks (give_task), logs (npc_logs) and config (get_npc_config) \
tell what an NPC does and why. Saving keeps a new version: restore_behaviour brings an old one \
back. Ask before release_npc: it deletes an NPC for good.";

/// What a caller may do here. Staff signed in without the `admin` or
/// `supervisor` role read (as everywhere else in the API); everyone else (the
/// owner of a player's client, the machines' token, an admin) may do all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Full,
    ReadOnly,
}

fn allowed(access: Access, tool: &Value) -> bool {
    access == Access::Full || tool["annotations"]["readOnlyHint"] == true
}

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

async fn rpc(
    State(api): State<Api>,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    Json(req): Json<Value>,
) -> Response {
    // Who acts: the staff member signed in (the API puts it there), else "mcp".
    let who = headers
        .get(operator::ACTOR)
        .and_then(|v| v.to_str().ok())
        .map(|v| format!("mcp:{v}"))
        .unwrap_or_else(|| "mcp".into());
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
        "tools/list" => {
            ok(&id, json!({ "tools": tools().into_iter().filter(|t| allowed(access, t)).collect::<Vec<_>>() }))
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let Some(tool) = tools().into_iter().find(|t| t["name"] == name) else {
                return fail(&id, -32602, format!("unknown tool '{name}'"));
            };
            if !allowed(access, &tool) {
                // Said to the assistant as a tool's failure, so it tells its owner.
                let refused = format!("'{name}' changes things: it needs the admin or supervisor role");
                return ok(&id, json!({ "content": [{ "type": "text", "text": refused }], "isError": true }));
            }
            // A tool that fails says why, for the assistant to correct itself.
            let result = match call(&api, name, args, &who).await {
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
        tool("client_dashboard", "Dashboard", "The client's overview: its NPCs, what they do, and the lines worth a look in the last minutes.", json!({}), &[], read.clone()),
        tool("llm_settings", "Language model settings", "The language model in force and what the studio set (keys never shown).", json!({}), &[], read.clone()),
        tool("list_definitions", "List definitions in use", "The character definitions this client plays, and which NPC each is tied to.", json!({}), &[], read.clone()),
        tool(
            "catalog",
            "What a behaviour can use",
            "The building blocks to write with: for `minds`, the actions, dialogues and inputs a mind may name; for `definitions`, the minds, dialogues and roles a definition may name.",
            json!({ "kind": { "type": "string", "enum": ["minds", "definitions"] } }),
            &["kind"],
            read.clone(),
        ),
        tool(
            "delete_behaviour",
            "Delete a behaviour",
            "Remove the owner's version of a dialogue, mind or definition (its history stays; the shipped template, if any, comes back). Refused while another behaviour uses it. Ask the owner first.",
            json!({ "kind": kind, "name": name }),
            &["kind", "name"],
            json!({ "readOnlyHint": false, "destructiveHint": true }),
        ),
        tool(
            "forget_memory",
            "Forget a memory",
            "Erase one note of an NPC's memory (`memory_id`, from read_memories), or all of them with `all: true`. Ask the owner first.",
            json!({ "id": id, "memory_id": { "type": "string" }, "all": { "type": "boolean" } }),
            &["id"],
            json!({ "readOnlyHint": false, "destructiveHint": true }),
        ),
        tool("list_tasks", "List an NPC's tasks", "The tasks given to an NPC, with their state.", json!({ "id": id }), &["id"], read.clone()),
        tool(
            "give_task",
            "Give a task",
            "Give an NPC a task (`kind`, with its `params`; see the task kinds in the npc://docs/client resource). `force_online` brings it into game now if it is off its hours.",
            json!({ "id": id, "kind": { "type": "string" }, "params": { "type": "object" }, "force_online": { "type": "boolean" } }),
            &["id", "kind"],
            write.clone(),
        ),
        tool("cancel_task", "Cancel a task", "Stop a task that is not over.", json!({ "id": id, "task_id": { "type": "integer" } }), &["id", "task_id"], write.clone()),
        tool(
            "npc_logs",
            "An NPC's recent log lines",
            "Its recent log lines, to see why it acts as it does. `since`: only lines after this sequence number (the `lastSeq` of a previous call); `level`: error, warn, info, debug or trace.",
            json!({ "id": id, "since": { "type": "integer" }, "level": { "type": "string" } }),
            &["id"],
            read.clone(),
        ),
        tool("get_npc_config", "An NPC's configuration", "Its role, what is set by hand over it, and the effective result.", json!({ "id": id }), &["id"], read.clone()),
        tool("suggest_name", "Suggest a name", "A free name for a new NPC, proposed by the game's name generator.", json!({}), &[], read.clone()),
        tool("check_name", "Check a name", "Whether an NPC could take this name in game: free, taken, invalid (not a first and a last name) or unchecked.", json!({ "name": { "type": "string" } }), &["name"], read.clone()),
        tool("rename_character", "Rename a character", "Rename a character (`key`, a definition's name) and its NPC in game with it. The gateway decides: name free in the whole game, once a day, not while sanctioned.", json!({ "key": { "type": "string" }, "name": { "type": "string" } }), &["key", "name"], write.clone()),
        tool("suggest_persona", "Suggest a persona", "A persona text proposed by the language model from a few words (`hint`), or an improvement of `current`. Nothing is saved: put it in the definition with save_behaviour.", json!({ "name": { "type": "string" }, "hint": { "type": "string" }, "current": { "type": "string" }, "lang": { "type": "string", "description": "fr by default for this owner" } }), &["name"], read.clone()),
        tool("talk_to_character", "Talk to a character", "Say a line to a character as a player would, out of game: its written dialogues (as saved) answer first, then its model, as in game; `source` says which. `form` is the character as the studio holds it (its definition, as JSON); `history` the talk so far as [who, what] pairs, who being player or npc; `choices` the `choice` of each earlier answer, one per line of the player; `lang` the language of the player's game (fr, en…); `without_model` what players hear when no model is on. Nothing is kept.", json!({ "form": { "type": "object" }, "text": { "type": "string" }, "history": { "type": "array", "items": { "type": "array", "items": { "type": "string" } } }, "choices": { "type": "array", "items": { "type": ["integer", "null"] } }, "lang": { "type": "string" }, "without_model": { "type": "boolean" } }), &["form", "text"], read.clone()),
        tool("set_llm_settings", "Set the language model", "Change the language model settings, in force at once and kept: enabled, baseUrl, apiKey, model, timeoutMs, maxConcurrency (and the others llm_settings shows). Only the fields given change.", json!({ "settings": { "type": "object", "description": "The fields to change, in the shape llm_settings shows" } }), &["settings"], write.clone()),
        tool("test_llm", "Test a model server", "Whether a model server answers with this address and key, and the models it offers. No argument: the one in force.", json!({ "base_url": { "type": "string" }, "api_key": { "type": "string" }, "provider": { "type": "string" } }), &[], read.clone()),
        tool("export_npc", "Export an NPC", "Everything of an NPC (definition, memory, needs, promises) as a package another client can import.", json!({ "id": id }), &["id"], read.clone()),
        tool("import_npc", "Import an NPC", "Take an NPC another client exported (`package`, as export_npc gave it), optionally played on one of this client's definitions.", json!({ "package": { "type": "object" }, "definition": { "type": "string" } }), &["package"], write.clone()),
        tool("import_behaviour", "Import a behaviour", "Keep a behaviour someone shared (its YAML) as a new version of the owner's. A mind's or definition's name is required; a dialogue's is its id.", json!({ "kind": kind, "yaml": { "type": "string" }, "name": { "type": "string" } }), &["kind", "yaml"], write.clone()),
        tool("backup", "Back up the client", "All the owner's behaviours, and what each NPC remembers, as one JSON document, for restore. To take characters to another client: `memories: false` leaves out what players told them, `keys` (comma separated) takes only those.", json!({ "memories": { "type": "boolean" }, "keys": { "type": "string" } }), &[], read.clone()),
        tool("clear_old_npcs", "Delete old NPCs", "Delete for good the paused NPCs of before the studio (no character, never declared by this client), 100 at a time: call again while `remaining` is above 0. Ask the owner first.", json!({}), &[], json!({ "readOnlyHint": false, "destructiveHint": true })),
        tool("delete_characters", "Delete characters", "Delete the characters `keys` (or `everything: true`), what only they named, and their NPCs with their memory. Back up first, and ask the owner.", json!({ "keys": { "type": "array", "items": { "type": "string" } }, "everything": { "type": "boolean" } }), &[], json!({ "readOnlyHint": false, "destructiveHint": true })),
        tool("restore", "Restore a backup", "Put a backup (`backup`, as the backup tool gave it) back: each behaviour as a new version (nothing is overwritten), memory and needs of NPCs that have none yet.", json!({ "backup": { "type": "object" } }), &["backup"], write.clone()),
        tool("list_unheard", "Sentences an NPC did not hear", "What was said near an NPC that it did not take in yet.", json!({ "id": id }), &["id"], read.clone()),
        tool("forget_unheard", "Forget unheard sentences", "Erase one unheard sentence (`key`), or all of an NPC's. Ask the owner first.", json!({ "id": id, "key": { "type": "string" } }), &["id"], json!({ "readOnlyHint": false, "destructiveHint": true })),
        tool("list_schedule_patterns", "List shift patterns", "The shift patterns NPCs work by (hours of each day).", json!({}), &[], read.clone()),
        tool("get_schedule_pattern", "One shift pattern", "A shift pattern: its days, its description.", json!({ "name": name }), &["name"], read.clone()),
        tool("save_schedule_pattern", "Save a shift pattern", "Create or edit a shift pattern: `days` are strings of letters (see schedule_legend).", json!({ "name": name, "description": { "type": "string" }, "days": { "type": "array", "items": { "type": "string" } } }), &["name", "days"], write.clone()),
        tool("delete_schedule_pattern", "Delete a shift pattern", "Remove a shift pattern. Ask the owner first.", json!({ "name": name }), &["name"], json!({ "readOnlyHint": false, "destructiveHint": true })),
        tool("import_schedule", "Import shift patterns", "Import patterns from YAML (the format of config/schedules.yaml; absent: that file). `mode`: merge (default) or replace.", json!({ "yaml": { "type": "string" }, "mode": { "type": "string" } }), &[], write.clone()),
        tool("schedule_legend", "Shift letters", "What each letter of a shift pattern means.", json!({}), &[], read.clone()),
        tool("get_activity_actions", "Actions of each activity", "The actions an NPC may do in each activity of its shift.", json!({}), &[], read.clone()),
        tool("set_activity_actions", "Set the actions of activities", "Replace the actions of the activities given (the others stay): { activity: [actions] }.", json!({ "actions": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "string" } } } }), &["actions"], write.clone()),
        tool("list_villages", "List villages", "The villages, their NPCs and warehouse (workplace).", json!({}), &[], read.clone()),
        tool("set_workplace", "Set a village's workplace", "Set the warehouse of a village (`code`): `warehouse_id` (uuid), optionally `warehouse_code` and `scenename`.", json!({ "code": { "type": "string" }, "warehouse_id": { "type": "string" }, "warehouse_code": { "type": "string" }, "scenename": { "type": "string" } }), &["code", "warehouse_id"], write.clone()),
        tool("delete_workplace", "Remove a village's workplace", "Forget the warehouse of a village. Ask the owner first.", json!({ "code": { "type": "string" } }), &["code"], json!({ "readOnlyHint": false, "destructiveHint": true })),
        tool("set_npc_config", "Configure an NPC", "Set by hand over its role: role, villageCode, storekeeperSlot and the overrides get_npc_config shows. Only the fields given change. Refused for an NPC played on a definition (edit the definition).", json!({ "id": id, "patch": { "type": "object" } }), &["id", "patch"], write.clone()),
        tool("reassign_npc", "Forget an NPC's role", "Forget its role (not what is set by hand): it is given one again.", json!({ "id": id }), &["id"], write.clone()),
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

async fn call(api: &Api, name: &str, args: Value, who: &str) -> Result<Value, String> {
    let st = || State(api.clone());
    let e = |e: crate::error::NpcError| e.to_string();
    let op = || State(Operator { cfg: Arc::clone(&api.cfg), shared: Arc::clone(&api.shared) });
    let actor = || {
        let mut h = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(who) {
            h.insert(operator::ACTOR, v);
        }
        h
    };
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
        "client_dashboard" => super::dashboard(st()).await.map_err(e)?.0,
        "llm_settings" => super::llm_get(st()).await.map_err(e)?.0,
        "list_definitions" => super::definitions(st()).await.0,
        "catalog" => match need(&args, "kind")?.as_str() {
            "minds" => super::mind_catalog(st()).await.0,
            "definitions" => super::definition_catalog(st()).await.0,
            other => return Err(format!("no catalog for '{other}': minds or definitions")),
        },
        "delete_behaviour" => {
            let (kind, name) = (need(&args, "kind")?, need(&args, "name")?);
            super::content_delete(st(), Path((kind.clone(), name.clone()))).await.map_err(e)?;
            json!({ "deleted": { "kind": kind, "name": name } })
        }
        "clear_old_npcs" => super::cast::clear_old(st()).await.map_err(e)?.0,
        "delete_characters" => {
            let b = serde_json::from_value(args.clone()).map_err(|x| x.to_string())?;
            super::cast::delete(st(), Json(b)).await.map_err(e)?.0
        }
        "forget_memory" => {
            let id = npc_id(&args)?;
            if args.get("all").and_then(Value::as_bool) == Some(true) {
                super::forget_all(st(), Path(id)).await.map_err(e)?.0
            } else {
                let memory =
                    need(&args, "memory_id").map_err(|_| "`memory_id` or `all: true` is required".to_string())?;
                super::forget(st(), Path((id, memory.clone()))).await.map_err(e)?;
                json!({ "forgotten": memory })
            }
        }
        "list_tasks" => operator::list_tasks(op(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "give_task" => {
            let body = serde_json::from_value(json!({
                "kind": need(&args, "kind")?,
                "params": args.get("params").cloned(),
                "forceOnline": args.get("force_online").and_then(Value::as_bool).unwrap_or(false),
            }))
            .map_err(|x| x.to_string())?;
            operator::create_task(op(), actor(), Path(npc_id(&args)?), Json(body)).await.map_err(e)?.1 .0
        }
        "cancel_task" => {
            let task = args.get("task_id").and_then(Value::as_i64).ok_or("`task_id` is required")?;
            operator::cancel_task(op(), actor(), Path((npc_id(&args)?, task))).await.map_err(e)?.0
        }
        "npc_logs" => {
            let q = serde_json::from_value(json!({
                "since": args.get("since").and_then(Value::as_u64).unwrap_or(0),
                "level": text(&args, "level"),
            }))
            .map_err(|x| x.to_string())?;
            operator::logs(op(), Path(npc_id(&args)?), Query(q)).await.map_err(e)?.0
        }
        "get_npc_config" => operator::config(op(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "suggest_name" => super::suggest_name(st()).await.map_err(e)?.0,
        "check_name" => {
            let q = serde_json::from_value(json!({ "name": need(&args, "name")? })).map_err(|x| x.to_string())?;
            super::check_name(st(), Query(q)).await.0
        }
        "rename_character" => {
            let body = serde_json::from_value(json!({ "name": need(&args, "name")? })).map_err(|x| x.to_string())?;
            super::rename_character(st(), Path(need(&args, "key")?), Json(body)).await.map_err(e)?.0
        }
        "suggest_persona" => {
            let body = serde_json::from_value(json!({
                "name": need(&args, "name")?,
                "hint": text(&args, "hint").unwrap_or_default(),
                "current": text(&args, "current").unwrap_or_default(),
                "lang": text(&args, "lang").unwrap_or_else(|| "fr".into()),
            }))
            .map_err(|x| x.to_string())?;
            super::suggest_persona(st(), Json(body)).await.map_err(e)?.0
        }
        "talk_to_character" => {
            let body = serde_json::from_value(json!({
                "form": args.get("form").cloned().ok_or("`form` is required")?,
                "text": need(&args, "text")?,
                "history": args.get("history").cloned().unwrap_or(json!([])),
                "choices": args.get("choices").cloned().unwrap_or(json!([])),
                "lang": text(&args, "lang"),
                "withoutModel": args.get("without_model").and_then(Value::as_bool).unwrap_or(false),
            }))
            .map_err(|x| x.to_string())?;
            super::talk_to_character(st(), Json(body)).await.map_err(e)?.0
        }
        "set_llm_settings" => {
            let change = serde_json::from_value(args.get("settings").cloned().ok_or("`settings` is required")?)
                .map_err(|x| x.to_string())?;
            super::llm_put(st(), Json(change)).await.map_err(e)?.0
        }
        "test_llm" => {
            let body = serde_json::from_value(json!({
                "baseUrl": text(&args, "base_url"), "apiKey": text(&args, "api_key"), "provider": text(&args, "provider"),
            }))
            .map_err(|x| x.to_string())?;
            super::llm_test(st(), Json(body)).await.map_err(e)?.0
        }
        "export_npc" => serde_json::to_value(super::export(st(), Path(npc_id(&args)?)).await.map_err(e)?.0)
            .map_err(|x| x.to_string())?,
        "import_npc" => {
            let body = serde_json::from_value(json!({
                "package": args.get("package").cloned().ok_or("`package` is required")?,
                "definition": text(&args, "definition"),
            }))
            .map_err(|x| x.to_string())?;
            super::import(st(), Json(body)).await.map_err(e)?.1 .0
        }
        "import_behaviour" => {
            let body = serde_json::from_value(json!({ "yaml": need(&args, "yaml")?, "name": text(&args, "name") }))
                .map_err(|x| x.to_string())?;
            super::content_import(st(), Path(need(&args, "kind")?), Json(body)).await.map_err(e)?.1 .0
        }
        "backup" => {
            let q = serde_json::from_value(args.clone()).map_err(|x| x.to_string())?;
            let r = super::backup(st(), Query(q)).await.map_err(e)?;
            let bytes = axum::body::to_bytes(r.into_body(), 64 * 1024 * 1024).await.map_err(|x| x.to_string())?;
            serde_json::from_slice(&bytes).map_err(|x| x.to_string())?
        }
        "restore" => {
            let body = serde_json::from_value(args.get("backup").cloned().ok_or("`backup` is required")?)
                .map_err(|x| x.to_string())?;
            super::restore(st(), Json(body)).await.map_err(e)?.0
        }
        "list_unheard" => super::unheard(st(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        "forget_unheard" => match text(&args, "key") {
            Some(key) => {
                super::forget_one_unheard(st(), Path((npc_id(&args)?, key.clone()))).await.map_err(e)?;
                json!({ "forgotten": key })
            }
            None => super::forget_unheard(st(), Path(npc_id(&args)?)).await.map_err(e)?.0,
        },
        "list_schedule_patterns" => operator::patterns(op()).await.map_err(e)?.0,
        "get_schedule_pattern" => operator::pattern(op(), Path(need(&args, "name")?)).await.map_err(e)?.0,
        "save_schedule_pattern" => {
            let name = need(&args, "name")?;
            let body = || {
                serde_json::from_value(json!({
                    "name": name, "description": text(&args, "description"),
                    "days": args.get("days").cloned().ok_or("`days` is required")?,
                }))
                .map_err(|x: serde_json::Error| x.to_string())
            };
            if operator::pattern(op(), Path(name.clone())).await.is_ok() {
                operator::update_pattern(op(), actor(), Path(name.clone()), Json(body()?)).await.map_err(e)?.0
            } else {
                operator::create_pattern(op(), actor(), Json(body()?)).await.map_err(e)?.1 .0
            }
        }
        "delete_schedule_pattern" => {
            let name = need(&args, "name")?;
            operator::delete_pattern(op(), actor(), Path(name.clone())).await.map_err(e)?;
            json!({ "deleted": name })
        }
        "import_schedule" => {
            let body = serde_json::from_value(json!({ "yaml": text(&args, "yaml"), "mode": text(&args, "mode") }))
                .map_err(|x| x.to_string())?;
            operator::import(op(), actor(), Json(body)).await.map_err(e)?.0
        }
        "schedule_legend" => operator::legend().await.0,
        "get_activity_actions" => operator::activity_actions(op()).await.0,
        "set_activity_actions" => {
            let body = serde_json::from_value(args.get("actions").cloned().ok_or("`actions` is required")?)
                .map_err(|x| x.to_string())?;
            operator::set_activity_actions(op(), actor(), Json(body)).await.map_err(e)?.0
        }
        "list_villages" => operator::villages(op()).await.map_err(e)?.0,
        "set_workplace" => {
            let body = serde_json::from_value(json!({
                "warehouseId": need(&args, "warehouse_id")?,
                "warehouseCode": text(&args, "warehouse_code"),
                "scenename": text(&args, "scenename"),
            }))
            .map_err(|x| x.to_string())?;
            operator::set_workplace(op(), actor(), Path(need(&args, "code")?), Json(body)).await.map_err(e)?.0
        }
        "delete_workplace" => {
            let code = need(&args, "code")?;
            operator::delete_workplace(op(), actor(), Path(code.clone())).await.map_err(e)?;
            json!({ "deleted": code })
        }
        "set_npc_config" => {
            let patch = args.get("patch").and_then(Value::as_object).cloned().ok_or("`patch` is required")?;
            operator::patch_config(op(), actor(), Path(npc_id(&args)?), Json(patch)).await.map_err(e)?.0
        }
        "reassign_npc" => operator::reassign(op(), actor(), Path(npc_id(&args)?)).await.map_err(e)?.0,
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
        assert_eq!(names.len(), 55);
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
        // Staff without the admin role keep the reading tools only.
        let readable = tools().iter().filter(|t| allowed(Access::ReadOnly, t)).count();
        assert!(readable > 10 && readable < tools().len());
        assert!(tools()
            .iter()
            .filter(|t| t["annotations"]["destructiveHint"] == true)
            .all(|t| !allowed(Access::ReadOnly, t)));
        assert!(tools().iter().all(|t| allowed(Access::Full, t)));
        assert!(RESOURCES.iter().all(|r| r.3.len() > 500));
    }
}
