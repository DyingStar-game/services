use async_trait::async_trait;
use serde_json::json;
use tracing::info;

use super::Conversation;
use crate::{actions::ActionContext, error::Result, npc::lines};

/// Sends one short hello via `player/client_action`. The Godot server is
/// expected to route this to the target player as a chat message.
pub struct Greet;

#[async_trait]
impl Conversation for Greet {
    fn name(&self) -> &'static str {
        "greet"
    }

    async fn run(&self, ctx: &mut ActionContext, target_uuid: &str, target_name: Option<&str>) -> Result<()> {
        // In the language of the player's game, known once they have spoken; nameless rather than a UUID.
        let lang = ctx.world.players.get(target_uuid).and_then(|p| p.conversation_lang.clone());
        let hello = lines::pick(lines::HELLO, lang.as_deref(), target_uuid.bytes().map(usize::from).sum());
        let text = match target_name {
            Some(name) => format!("{} {name}.", hello.trim_end_matches('.')),
            None => hello.to_string(),
        };
        info!(npc = %ctx.npc_name, target = %target_uuid, %text, "greet");
        ctx.send
            .send(
                "player",
                "client_action",
                json!({
                    "action": "dialog",
                    "to": target_uuid,
                    "text": text,
                    "uuid": ctx.world.my_uuid,
                }),
            )
            .await?;
        Ok(())
    }
}
