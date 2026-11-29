//! The behaviours a client's owner writes in its studio (`docs/NPC_CLIENT.md`):
//! dialogues, minds, definitions. Kept in the client's own store, versioned
//! (history, restore), checked before they are kept; YAML is how they travel
//! (export, import). The files shipped with the client are templates, read
//! only: an owner's behaviour of the same name wins over its template.
//!
//! A dialogue saved reaches the NPCs in game that use it at once; a mind or a
//! definition, at an NPC's next session.

use std::{collections::HashMap, sync::Arc};

use serde::Serialize;
use tracing::warn;

use super::{brain::Shared, store::Store, ClientConfig};
use crate::{
    dialogue::Dialogue,
    error::{NpcError, Result},
    mind::Mind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Dialogue,
    Mind,
    Definition,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "dialogues" | "dialogue" => Ok(Self::Dialogue),
            "minds" | "mind" => Ok(Self::Mind),
            "definitions" | "definition" => Ok(Self::Definition),
            other => {
                Err(NpcError::NotFound(format!("no behaviours of kind '{other}' (dialogues, minds, definitions)")))
            }
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Mind => "mind",
            Self::Definition => "definition",
        }
    }
}

/// A behaviour's name: what names it in the other behaviours.
pub fn name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Checked as the client would load it; the name the text gives must be its name.
pub fn check(kind: Kind, name: &str, yaml: &str) -> Result<()> {
    if !name_ok(name) {
        return Err(NpcError::BadRequest("a name: 1 to 64 letters, digits, '_' or '-'".into()));
    }
    match kind {
        Kind::Dialogue => {
            let d = Dialogue::parse(yaml)?;
            if d.id != name {
                return Err(NpcError::BadRequest(format!("its id is '{}', not '{name}'", d.id)));
            }
        }
        Kind::Mind => {
            let m = Mind::parse(yaml)?;
            let spec = crate::npc::spec::NpcSpec::bare("", "");
            let known: Vec<&str> =
                crate::actions::ActionRegistry::catalogue(&spec, None).iter().map(|a| a.name()).collect();
            if let Some(a) = m.actions().into_iter().find(|a| !known.contains(a)) {
                return Err(NpcError::BadRequest(format!("unknown action '{a}'")));
            }
        }
        Kind::Definition => {
            super::definition::Definition::parse(yaml)?;
        }
    }
    Ok(())
}

/// The shipped templates of a kind: `(name, yaml)`.
pub fn templates(cfg: &ClientConfig, kind: Kind) -> Vec<(String, String)> {
    let dir = match kind {
        Kind::Dialogue => cfg.dialogues.clone(),
        Kind::Mind => cfg.minds.clone(),
        Kind::Definition => cfg.definitions.clone(),
    };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            (path.extension()?.to_str()? == "yaml").then_some(())?;
            let yaml = std::fs::read_to_string(&path).ok()?;
            let name = match kind {
                Kind::Dialogue => Dialogue::parse(&yaml).ok()?.id,
                Kind::Definition => path.file_stem()?.to_str()?.to_string(),
                Kind::Mind => path.file_stem()?.to_str()?.to_string(),
            };
            Some((name, yaml))
        })
        .collect();
    out.sort();
    out
}

/// The owner's dialogues and minds over the shipped ones, at start.
pub async fn overlay(
    store: &Store,
    dialogues: &mut HashMap<String, Arc<Dialogue>>,
    minds: &mut HashMap<String, Arc<Mind>>,
) -> Result<()> {
    for v in store.latest(Kind::Dialogue.key()).await? {
        match v.yaml.as_deref().map(Dialogue::parse) {
            Some(Ok(d)) => {
                dialogues.insert(v.name, Arc::new(d));
            }
            Some(Err(e)) => warn!(dialogue = %v.name, error = %e, "kept dialogue no longer valid; skipped"),
            None => {}
        }
    }
    for v in store.latest(Kind::Mind.key()).await? {
        match v.yaml.as_deref().map(Mind::parse) {
            Some(Ok(m)) => {
                minds.insert(v.name, Arc::new(m));
            }
            Some(Err(e)) => warn!(mind = %v.name, error = %e, "kept mind no longer valid; skipped"),
            None => {}
        }
    }
    Ok(())
}

/// Bring a behaviour just saved (or deleted) into play. A deleted one falls
/// back on its template, if any.
pub fn apply(shared: &Shared, cfg: &ClientConfig, kind: Kind, name: &str, yaml: Option<&str>) -> Result<()> {
    let text = match yaml {
        Some(y) => Some(y.to_string()),
        None => templates(cfg, kind).into_iter().find(|(n, _)| n == name).map(|(_, y)| y),
    };
    match kind {
        Kind::Dialogue => {
            let d = text.as_deref().map(Dialogue::parse).transpose()?;
            let mut all = shared.dialogues.write().unwrap();
            match &d {
                Some(d) => {
                    all.insert(name.to_string(), Arc::new(d.clone()));
                }
                None => {
                    all.remove(name);
                }
            }
            drop(all);
            // The NPCs in game that have it take the new one; those whose
            // conversation was in it start it afresh.
            if let Some(d) = d {
                let mut reached = 0;
                for talks in shared.board.talks.lock().unwrap().values() {
                    let mut t = talks.lock().unwrap();
                    if t.has(name) {
                        t.add(d.clone());
                        reached += 1;
                    }
                }
                tracing::info!(dialogue = %name, npcs = reached, "dialogue updated in game");
            }
        }
        Kind::Mind => {
            let m = text.as_deref().map(Mind::parse).transpose()?;
            let mut all = shared.minds.write().unwrap();
            match m {
                Some(m) => all.insert(name.to_string(), Arc::new(m)),
                None => all.remove(name),
            };
        }
        // Read at the next start.
        Kind::Definition => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIALOGUE: &str = "format_version: 1\nid: accueil\nstart: { match: [bonjour], node: a }\nnodes:\n  a: { say: \"Salut !\", end: true }\n";

    #[test]
    fn a_behaviour_is_checked_under_its_own_name() {
        assert!(check(Kind::Dialogue, "accueil", DIALOGUE).is_ok());
        assert!(check(Kind::Dialogue, "autre", DIALOGUE).is_err(), "its id names it");
        assert!(check(Kind::Dialogue, "accueil", "format_version: 1\nid: accueil").is_err());
        assert!(check(Kind::Dialogue, "a b", DIALOGUE).is_err(), "a name without spaces");
        assert!(Kind::parse("dialogues").is_ok() && Kind::parse("scripts").is_err());
    }
}
