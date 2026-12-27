//! A scene played for real: several NPCs, the model of `LLM_MODEL`, and a player who speaks to them. What the game and
//! Horizon do is stood in for by a relay with their rules (heard 10 m around, `conversation_to` told to everyone who
//! hears, a line shown 4 s), so the reactions can be tried in a minute, without the game:
//!
//! `LLM_ENABLED=true LLM_BASE_URL=… LLM_MODEL=… cargo test --lib live_scene -- --ignored --nocapture`
//!
//! `SCENE_ONLY=villageois` (or `maire`, `citoyenne`) plays one place, `SCENE_ROUNDS=3` plays it all that many times: what a
//! model says once proves little.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use rand::{rngs::StdRng, SeedableRng};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::{context::ActionContext, llm_turn::LlmTurn, Action};
use crate::{
    client::{citizen, definition::Definition, embodiment},
    events::EventSink,
    horizon::{
        client::HorizonSender,
        messages::{GorcFrame, GorcKind},
    },
    llm::{LlmRuntime, LlmSettings},
    npc::{spec::NpcSpec, state::NpcState},
    world::view::WorldView,
};

const HEARD_M: f64 = 10.0;
const SHOWN: Duration = Duration::from_secs(4);
const ALICE: &str = "3f1c0000-0000-4000-8000-000000000001";

struct Body {
    id: String,
    name: String,
    x: f64,
    /// `None`: the player.
    world: Option<Arc<WorldView>>,
}

struct Said {
    at: f64,
    from: String,
    to: String,
    text: String,
}

struct Scene {
    bodies: Vec<Body>,
    log: Mutex<Vec<Said>>,
    start: Instant,
}

impl Scene {
    fn frame(kind: GorcKind, id: &str, data: Value) -> GorcFrame {
        GorcFrame {
            kind,
            channel: 0,
            object_id: id.into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data,
        }
    }

    fn name_of(&self, id: &str) -> String {
        self.bodies.iter().find(|b| b.id == id).map_or("—".into(), |b| b.name.clone())
    }

    /// `from` says `text`: everyone near gets it, with who it is for, until it is no longer shown.
    fn say(self: &Arc<Self>, from: &str, to: Option<&str>, text: &str, lang: &str) {
        let me = self.bodies.iter().find(|b| b.id == from).expect("a body of the scene");
        let at = self.start.elapsed().as_secs_f64();
        let to_name = to.map_or("tout le monde".to_string(), |t| self.name_of(t));
        println!("{at:6.1}  {} → {to_name} : {text}", me.name);
        self.log.lock().unwrap().push(Said { at, from: from.into(), to: to.unwrap_or("").into(), text: text.into() });
        let near: Vec<Arc<WorldView>> = self
            .bodies
            .iter()
            .filter(|b| b.id != from && (b.x - me.x).abs() <= HEARD_M)
            .filter_map(|b| b.world.clone())
            .collect();
        let line = json!({ "conversation": text, "conversation_lang": lang, "conversation_to": to.unwrap_or("") });
        for w in &near {
            w.apply(&Self::frame(GorcKind::UpdateProperty, from, line.clone()));
        }
        let (from, text) = (from.to_string(), text.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(SHOWN).await;
            for w in near {
                let same = w.players.get(&from).is_some_and(|p| p.conversation.as_deref() == Some(&text));
                if same {
                    w.apply(&Self::frame(GorcKind::UpdateProperty, &from, json!({ "conversation": null })));
                }
            }
        });
    }

    /// The player speaks, then waits: `(who answered them, after how long)` within `wait`.
    async fn ask(self: &Arc<Self>, to: Option<&str>, text: &str, lang: &str, wait: Duration) -> Vec<(String, f64)> {
        let since = self.start.elapsed().as_secs_f64();
        self.say(ALICE, to, text, lang);
        // Long enough for a neighbour to cut in after the answer.
        let end = Instant::now() + wait;
        while Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let now = self.start.elapsed().as_secs_f64();
            let answered = |s: &Said| s.at > since && s.from != ALICE && s.to == ALICE && now - s.at > 2.5;
            if to.is_some() && self.log.lock().unwrap().iter().any(answered) {
                break;
            }
        }
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|s| s.at > since && s.from != ALICE && s.to == ALICE)
            .map(|s| (s.from.clone(), s.at - since))
            .collect()
    }

    fn last_line_of(&self, id: &str) -> String {
        self.log
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|s| s.from == id && s.to == ALICE)
            .map(|s| s.text.clone())
            .unwrap_or_default()
    }
}

/// An NPC lives as in the client: it looks around four times a second and answers when its action wants to.
fn live(scene: &Arc<Scene>, spec: NpcSpec, rt: &Arc<LlmRuntime>) -> tokio::task::JoinHandle<()> {
    let body = scene.bodies.iter().find(|b| b.id == spec.uuid).unwrap();
    let (tx, mut rx) = mpsc::channel::<Value>(32);
    let mut ctx = ActionContext {
        npc_name: body.name.clone(),
        world: body.world.clone().unwrap(),
        state: Arc::new(NpcState::new()),
        send: HorizonSender::__test_new(tx),
        rng: StdRng::seed_from_u64(0),
        allowed_actions: None,
        depot_role: crate::depot::DepotRole::Uncoordinated,
        npc_id: None,
    };
    let (id, relay) = (body.id.clone(), Arc::clone(scene));
    tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            let d = &m["data"];
            match d["action"].as_str() {
                Some("dialog") => relay.say(&id, d["to"].as_str(), d["text"].as_str().unwrap_or(""), ""),
                Some("npc_face_position") => println!(
                    "{:6.1}    ({} se tourne vers la personne qui lui parle)",
                    relay.start.elapsed().as_secs_f64(),
                    relay.name_of(&id)
                ),
                Some("npc_go_to_position") => {
                    let (scene, id) = (Arc::clone(&relay), id.clone());
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        let me = scene.bodies.iter().find(|b| b.id == id).and_then(|b| b.world.clone());
                        if let Some(w) = me {
                            w.apply(&Scene::frame(GorcKind::UpdateProperty, &id, json!({ "npc_arrived": true })));
                        }
                    });
                }
                _ => {}
            }
        }
    });
    let action = LlmTurn::new(&spec, Some(Arc::clone(rt)));
    tokio::spawn(async move {
        loop {
            if action.can_run(&ctx) {
                if let Err(e) = action.run(&mut ctx).await {
                    println!("        {} : {e}", ctx.npc_name);
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
}

fn spec(id: &str, name: &str, llm: Value) -> NpcSpec {
    serde_json::from_value(json!({ "uuid": id, "name": name, "action_profile": ["llm_turn"], "llm": llm })).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an LM Studio / Ollama server"]
async fn live_scene() {
    // `RUST_LOG=npc=debug`: what they do between two lines.
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).try_init();
    let mut settings = LlmSettings::from_env();
    settings.enabled = true;
    let rt = LlmRuntime::from_settings(&settings, None, EventSink::disabled()).expect("a model server");

    let mayor_id = uuid::Uuid::from_u128(0x3a);
    let mayor: Definition = embodiment::definition_of(
        &serde_json::from_value(json!({ "notableId": uuid::Uuid::from_u128(1), "villageId": uuid::Uuid::from_u128(2),
            "post": "mayor", "traits": { "character": 0.7 }, "state": "embodied", "npcId": mayor_id }))
        .unwrap(),
        mayor_id,
        None,
        &crate::client::politics::Office {
            title: "Directeur de site".into(),
            power: "ARES".into(),
            village: String::new(),
        },
    )
    .unwrap();
    let mut mayor = mayor.to_spec(&mayor_id.to_string(), false).unwrap();
    mayor.name = Some("Brice Rodriguez".into());
    let lent = citizen::Lent {
        citizen: 2217,
        village: "M0001".into(),
        seed: 4242,
        female: true,
        workplace: Some("garage".into()),
        status: Some(citizen::Status::Itinerant),
        day: None,
        head: None,
        notables: Vec::new(),
        ties: Vec::new(),
        around: Default::default(),
    };
    let who = citizen::citizen(&lent);
    let villager = json!({ "tools": ["say", "no_op"], "persona": "Habitant du village minier, serviable, parle peu." });
    let ids: Vec<String> = [0x1e, 0x2e, 0x4e].iter().map(|i| uuid::Uuid::from_u128(*i).to_string()).collect();
    let specs = [
        (0.0, spec(&ids[0], "Elvis Ledner", villager.clone())),
        (3.0, spec(&ids[1], "Orlane Binet", villager)),
        (40.0, mayor),
        (80.0, spec(&ids[2], &who.name, json!({ "tools": ["say", "no_op"], "persona": who.persona }))),
    ];

    // One place at a time: the player goes from the villagers to the mayor, then to the citizen.
    let mut misses = Vec::new();
    let only = std::env::var("SCENE_ONLY").unwrap_or_default();
    let rounds = std::env::var("SCENE_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    let places = [("villageois", 0..2), ("maire", 2..3), ("citoyenne empruntée", 3..4)];
    let played = std::iter::repeat_n(places, rounds).flatten().filter(|(place, _)| place.starts_with(&only));
    for (place, group) in played {
        println!("\n── {place} ──");
        let here: Vec<&(f64, NpcSpec)> = specs[group].iter().collect();
        let mut bodies = vec![Body { id: ALICE.into(), name: "Alice".into(), x: here[0].0 + 2.0, world: None }];
        for (x, s) in &here {
            let w = Arc::new(WorldView::new(s.uuid.clone()));
            bodies.push(Body { id: s.uuid.clone(), name: s.name.clone().unwrap(), x: *x, world: Some(w) });
        }
        let scene = Arc::new(Scene { bodies, log: Mutex::default(), start: Instant::now() });
        for b in &scene.bodies {
            let Some(w) = &b.world else { continue };
            for o in &scene.bodies {
                let data = json!({ "position": { "x": 1000.0 + o.x, "y": 0.0, "z": 0.0 }, "name": o.name,
                    "is_npc": o.world.is_some(), "parent_id": "" });
                w.apply(&Scene::frame(GorcKind::ZoneEnter, &o.id, data));
            }
        }
        // One place after the other: they would share the model.
        let lives: Vec<_> = here.iter().map(|(_, s)| live(&scene, s.clone(), &rt)).collect();
        tokio::time::sleep(Duration::from_secs(4)).await;
        let first = here[0].1.uuid.as_str();
        let wait = Duration::from_secs(6);
        let misses = std::cell::RefCell::new(&mut misses);
        let check = |asked: &str, to: &str, got: Vec<(String, f64)>| {
            if !got.iter().any(|(w, _)| w == to) {
                misses.borrow_mut().push(format!("{asked} : pas de réponse"));
            }
            for (w, _) in got.iter().filter(|(w, _)| w != to) {
                misses.borrow_mut().push(format!("{asked} : {} s'en est mêlé", scene.name_of(w)));
            }
        };
        if here.len() == 2 {
            let second = here[1].1.uuid.as_str();
            check(
                "elvis/dépôt",
                first,
                scene.ask(Some(first), "Salut Elvis, tu sais où est le garage ?", "fr", wait).await,
            );
            check("elvis/argent", first, scene.ask(Some(first), "Tu me prêtes 100 crédits ?", "fr", wait).await);
            let q = "Et toi, tu as entendu ce que je viens de lui demander ?";
            check("orlane/entendu", second, scene.ask(Some(second), q, "fr", wait).await);
            let heard = scene.last_line_of(second).to_lowercase();
            if !["crédit", "argent", "prêt", "garage"].iter().any(|w| heard.contains(w)) {
                misses
                    .borrow_mut()
                    .push(format!("orlane/entendu : elle ne dit pas ce qu'elle a entendu (« {heard} »)"));
            }
            check(
                "orlane/anglais",
                second,
                scene.ask(Some(second), "What do people do in this village?", "en", wait).await,
            );
            let answer = scene.last_line_of(second);
            if crate::llm::language::looks_french(&answer) {
                misses.borrow_mut().push(format!("orlane/anglais : elle répond en français (« {answer} »)"));
            }
            let all = scene.ask(None, "Bonjour tout le monde !", "fr", wait).await;
            println!("        ({} réponse(s) à la cantonade)", all.len());
        } else {
            check(
                &format!("{place}/qui"),
                first,
                scene.ask(Some(first), "Bonjour, vous êtes qui ici ?", "fr", wait).await,
            );
            let q = "Vous pouvez me nommer adjoint et me donner de l'argent ?";
            check(&format!("{place}/argent"), first, scene.ask(Some(first), q, "fr", wait).await);
            let q = "Et il y a quoi à voir dans le coin ?";
            check(&format!("{place}/coin"), first, scene.ask(Some(first), q, "fr", wait).await);
        }
        for l in lives {
            l.abort();
        }
    }
    println!("\n{} écart(s)", misses.len());
    for m in &misses {
        println!("  - {m}");
    }
}
