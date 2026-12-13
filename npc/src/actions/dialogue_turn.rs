//! Dialogue trees played without a model (`docs/NPC_DIALOGUES.md`): the words a
//! player types open a tree and choose its branches; a node's written line is
//! said. With a live model `llm_turn` plays them instead (it phrases briefs and
//! understands free sentences); both share where each player stands.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use serde_json::json;
use tracing::info;

use super::{Action, ActionContext, ActionTiming, Layer};
use crate::{
    dialogue::{Dialogues, Line, Outcome},
    error::Result,
    llm::{
        perception::{perceive, Heard},
        LlmRuntime,
    },
};

/// How long a player who speaks keeps the NPC's attention.
const HOLD: Duration = Duration::from_secs(20);
/// A player already greeted is not greeted again before this.
const GREET_COOLDOWN: Duration = Duration::from_secs(600);

pub struct DialogueTurn {
    talks: Arc<Mutex<Dialogues>>,
    /// `llm_turn` is in the profile with a model of its own: it plays the trees.
    llm: Option<(crate::llm::LlmConfig, Arc<LlmRuntime>)>,
    /// Last line handled per player.
    handled: Mutex<HashMap<String, Instant>>,
    /// When each player was greeted (a bark), so as not to greet again at once.
    greeted: Mutex<HashMap<String, Instant>>,
}

impl DialogueTurn {
    pub fn new(talks: Arc<Mutex<Dialogues>>, spec: &crate::npc::spec::NpcSpec, llm: Option<Arc<LlmRuntime>>) -> Self {
        let llm = match (spec.action_profile.iter().any(|a| a == "llm_turn"), spec.llm.clone(), llm) {
            (true, Some(cfg), Some(rt)) => Some((cfg, rt)),
            _ => None,
        };
        Self { talks, llm, handled: Mutex::default(), greeted: Mutex::default() }
    }

    /// The model is there to play the trees.
    fn model_plays(&self) -> bool {
        self.llm.as_ref().is_some_and(|(cfg, rt)| cfg.enabled && rt.settings.enabled)
    }

    /// A player who came near and whom the NPC has a written greeting for (`barks.greeting`), when no model
    /// is there to greet him.
    fn newcomer(&self, ctx: &ActionContext) -> Option<String> {
        if self.model_plays() || ctx.send.is_silenced() {
            return None;
        }
        let talks = self.talks.lock().unwrap();
        if !talks.list.iter().any(|d| d.barks.contains_key("greeting")) {
            return None;
        }
        let now = Instant::now();
        let greeted = self.greeted.lock().unwrap();
        perceive(&ctx.world, now)
            .nearby
            .iter()
            .find(|n| {
                !n.is_npc
                    && !talks.in_dialogue(&n.uuid)
                    && greeted.get(&n.uuid).is_none_or(|t| now.saturating_duration_since(*t) >= GREET_COOLDOWN)
            })
            .map(|n| n.uuid.clone())
    }

    /// A player's line not answered yet.
    fn next(&self, ctx: &ActionContext) -> Option<Heard> {
        if self.model_plays() || ctx.send.is_silenced() || self.talks.lock().unwrap().list.is_empty() {
            return None;
        }
        let handled = self.handled.lock().unwrap();
        perceive(&ctx.world, Instant::now())
            .heard
            .into_iter()
            .find(|h| !h.is_npc && handled.get(&h.uuid).is_none_or(|t| h.at > *t))
    }

    async fn answer(&self, ctx: &mut ActionContext) -> Result<()> {
        let Some(h) = self.next(ctx) else {
            // Nobody spoke: a player who arrived is greeted from the written lines.
            let Some(to) = self.newcomer(ctx) else { return Ok(()) };
            self.greeted.lock().unwrap().insert(to.clone(), Instant::now());
            let Some(text) = self.talks.lock().unwrap().bark("greeting", Instant::now()) else { return Ok(()) };
            info!(npc = %ctx.npc_name, %text, "bark greeting");
            ctx.state.talk_for(HOLD);
            return ctx
                .send
                .send("player", "client_action", json!({ "action": "dialog", "to": to, "text": text, "uuid": ctx.world.my_uuid }))
                .await;
        };
        self.handled.lock().unwrap().insert(h.uuid.clone(), h.at);
        let now = Instant::now();
        let facts = crate::dialogue::dialogue_facts(&ctx.state);
        let mut outcome = {
            let mut talks = self.talks.lock().unwrap();
            talks.set_lang(h.lang.as_deref());
            talks.heard(&h.uuid, &h.text, now, &facts)
        };
        if matches!(outcome, Outcome::Ask { .. }) {
            // Words alone decide here: no model to read a free sentence.
            outcome = {
                let mut talks = self.talks.lock().unwrap();
                talks.set_lang(h.lang.as_deref());
                talks.resolve(&h.uuid, None, now)
            };
            if !matches!(outcome, Outcome::Reply { .. }) {
                crate::dialogue::note_unheard(ctx.npc_id, &h.text);
            }
        }
        let Outcome::Reply { dialogue, node, line, effects, emote, ended } = outcome else { return Ok(()) };
        for (fact, v) in effects {
            ctx.state.set(format!("fact:{fact}"), serde_json::to_value(v).unwrap_or_default());
        }
        if let Some(key) = emote {
            ctx.send.send("player", "client_action", json!({ "action": "emote", "key": key })).await?;
        }
        let text = match line {
            Line::Exact(t) | Line::Brief { fallback: Some(t), .. } => t,
            // A brief only a model can phrase: silence, the tree goes on.
            Line::Brief { fallback: None, .. } => {
                info!(npc = %ctx.npc_name, %dialogue, %node, "brief without a written line: nothing said without a model");
                return Ok(());
            }
        };
        info!(npc = %ctx.npc_name, %dialogue, %node, ended, %text, "dialogue");
        ctx.state.talk_for(HOLD);
        ctx.send
            .send(
                "player",
                "client_action",
                json!({ "action": "dialog", "to": h.uuid, "text": text, "uuid": ctx.world.my_uuid }),
            )
            .await
    }
}

#[async_trait]
impl Action for DialogueTurn {
    fn name(&self) -> &'static str {
        "dialogue"
    }

    /// As `llm_turn`: someone talking to the NPC comes first.
    fn layer(&self) -> Layer {
        Layer::Goal
    }

    fn priority(&self) -> i32 {
        101
    }

    fn timing(&self) -> ActionTiming {
        ActionTiming { timeout: Some(Duration::from_secs(10)), ..Default::default() }
    }

    fn can_run(&self, ctx: &ActionContext) -> bool {
        self.next(ctx).is_some() || self.newcomer(ctx).is_some()
    }

    async fn run(&self, ctx: &mut ActionContext) -> Result<()> {
        self.answer(ctx).await
    }

    fn chat_while_busy(&self, ctx: &ActionContext) -> bool {
        self.next(ctx).is_some()
    }

    async fn run_chat(&self, ctx: &mut ActionContext) -> Result<()> {
        self.answer(ctx).await
    }
}

#[cfg(test)]
mod tests {
    use rand::{rngs::StdRng, SeedableRng};
    use serde_json::Value;

    use super::*;
    use crate::{
        dialogue::{tests::FORGE, Dialogue},
        horizon::{
            client::HorizonSender,
            messages::{GorcFrame, GorcKind},
        },
        npc::state::NpcState,
        world::view::WorldView,
    };

    const ALICE: &str = "3f1c0000-0000-4000-8000-000000000001";
    const BOB: &str = "3f1c0000-0000-4000-8000-000000000002";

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

    fn world() -> Arc<WorldView> {
        let w = Arc::new(WorldView::new("me".into()));
        for (id, x, npc) in [("me", 1000.0, true), (ALICE, 1002.0, false), (BOB, 1003.0, true)] {
            w.apply(&frame(
                GorcKind::ZoneEnter,
                id,
                json!({"position": {"x": x, "y": 0.0, "z": 1000.0}, "is_npc": npc}),
            ));
        }
        w
    }

    fn say(w: &WorldView, id: &str, text: &str) {
        w.apply(&frame(GorcKind::UpdateProperty, id, json!({ "conversation": text })));
    }

    fn ctx(w: Arc<WorldView>) -> (ActionContext, tokio::sync::mpsc::Receiver<Value>) {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let c = ActionContext {
            npc_name: "Karl".into(),
            world: w,
            state: Arc::new(NpcState::new()),
            send: HorizonSender::__test_new(tx),
            rng: StdRng::seed_from_u64(0),
            allowed_actions: None,
            depot_role: crate::depot::DepotRole::Uncoordinated,
            npc_id: None,
        };
        (c, rx)
    }

    fn action(tree: &str) -> DialogueTurn {
        let spec: crate::npc::spec::NpcSpec = serde_json::from_value(json!({ "uuid": "me" })).unwrap();
        let talks = Arc::new(Mutex::new(Dialogues::new(vec![Dialogue::parse(tree).unwrap()])));
        DialogueTurn::new(talks, &spec, None)
    }

    #[tokio::test]
    async fn without_a_model_words_lead_and_written_lines_are_said() {
        let a = action(&FORGE.replace(
            "    llm: Propose d'aller chercher dix minerais à la mine ; insiste sur le danger",
            "    llm: Propose d'aller chercher dix minerais à la mine ; insiste sur le danger\n    say: \"Ramène-moi dix minerais. Et gare aux éboulis.\"",
        ));
        let w = world();
        let (mut c, mut rx) = ctx(Arc::clone(&w));
        say(&w, BOB, "du travail ?");
        assert!(!a.can_run(&c), "another NPC's line opens nothing");
        say(&w, ALICE, "Tu as du travail ?");
        assert!(a.can_run(&c) && a.chat_while_busy(&c));
        a.run(&mut c).await.unwrap();
        assert_eq!(rx.try_recv().unwrap()["data"]["text"], "Du travail ? Tu sais manier une pioche ?");
        assert!(!a.can_run(&c), "answered once");
        tokio::time::sleep(Duration::from_millis(5)).await;
        say(&w, ALICE, "évidemment");
        a.run_chat(&mut c).await.unwrap();
        assert_eq!(
            rx.try_recv().unwrap()["data"]["text"],
            "Ramène-moi dix minerais. Et gare aux éboulis.",
            "the written line of a brief"
        );
        assert_eq!(c.state.get("fact:has.quete_minerai"), Some(json!(true)));
    }

    #[tokio::test]
    async fn a_player_who_arrives_is_greeted_from_the_written_lines_once_and_only_if_there_are_some() {
        let with_barks = FORGE.replace("start:", "barks:\n  greeting: [\"Tiens, un visage.\", \"Bienvenue à la forge.\"]\nstart:");
        let a = action(&with_barks);
        let w = world();
        let (mut c, mut rx) = ctx(Arc::clone(&w));
        assert!(a.can_run(&c), "Alice is near and nobody greeted her");
        a.run(&mut c).await.unwrap();
        let said = rx.try_recv().unwrap();
        assert!(["Tiens, un visage.", "Bienvenue à la forge."].contains(&said["data"]["text"].as_str().unwrap()));
        assert_eq!(said["data"]["to"], ALICE, "to her, not to the other NPC");
        assert!(!a.can_run(&c), "greeted: not again at once");
        let (quiet, _) = (action(FORGE), ());
        assert!(!quiet.can_run(&c), "no written greeting: no greeting");
    }

    #[tokio::test]
    async fn a_brief_alone_says_nothing_without_a_model_but_the_tree_goes_on() {
        let a = action(FORGE);
        let w = world();
        let (mut c, mut rx) = ctx(Arc::clone(&w));
        say(&w, ALICE, "du boulot ?");
        a.run(&mut c).await.unwrap();
        rx.try_recv().unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        say(&w, ALICE, "oui");
        a.run(&mut c).await.unwrap();
        assert!(rx.try_recv().is_err(), "nothing to say without a model");
        assert_eq!(c.state.get("fact:has.quete_minerai"), Some(json!(true)), "but the node's facts are set");
    }

    #[test]
    fn a_live_model_plays_the_trees_instead() {
        let spec: crate::npc::spec::NpcSpec =
            serde_json::from_value(json!({ "uuid": "me", "action_profile": ["llm_turn"], "llm": {} })).unwrap();
        let rt = Arc::new(LlmRuntime::new(
            crate::llm::LlmSettings { enabled: true, default_model: "m".into(), ..Default::default() },
            Arc::new(crate::llm::backend::testing::FakeBackend::replying(&[])),
            None,
            crate::events::EventSink::disabled(),
        ));
        let talks = Arc::new(Mutex::new(Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()])));
        let a = DialogueTurn::new(Arc::clone(&talks), &spec, Some(Arc::clone(&rt)));
        let w = world();
        let (c, _rx) = ctx(Arc::clone(&w));
        say(&w, ALICE, "du travail ?");
        assert!(!a.can_run(&c), "llm_turn answers");
    }
}
