//! The behaviours a client's owner writes in its studio (`docs/NPC_CLIENT.md`):
//! dialogues, minds, definitions. Kept in the client's own store, versioned
//! (history, restore), checked before they are kept; YAML is how they travel
//! (export, import). The files shipped with the client are templates, read
//! only: an owner's behaviour of the same name wins over its template.
//!
//! A dialogue saved reaches the NPCs in game that use it at once; a mind or a
//! definition, at an NPC's next session.
//!
//! A **template** is a whole character to start from: a definition, the mind it
//! gets a copy of and its dialogues, in one text (`TemplateFile`). It is never
//! played. The client ships one per shipped definition; an owner keeps their
//! own (`Save as a template` in the studio).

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
    Template,
    /// What the narration writes of a notable the game makes (`client::portrait`).
    Portrait,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "dialogues" | "dialogue" => Ok(Self::Dialogue),
            "minds" | "mind" => Ok(Self::Mind),
            "definitions" | "definition" => Ok(Self::Definition),
            "templates" | "template" => Ok(Self::Template),
            "portraits" | "portrait" => Ok(Self::Portrait),
            other => Err(NpcError::NotFound(format!(
                "no behaviours of kind '{other}' (dialogues, minds, definitions, templates, portraits)"
            ))),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Mind => "mind",
            Self::Definition => "definition",
            Self::Template => "template",
            Self::Portrait => "portrait",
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
        Kind::Template => {
            TemplateFile::parse(yaml)?.check()?;
        }
        Kind::Portrait => {
            super::portrait::Portrait::parse(yaml)?;
        }
    }
    Ok(())
}

/// A whole character to start from (see the module's doc).
#[derive(Debug, Clone, serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateFile {
    pub format_version: u32,
    /// What it is, for the owner (`Cantinière`).
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Its definition, as written (`config/client/*.yaml`).
    pub definition: serde_yaml::Value,
    /// The mind a character made from it gets a copy of; none: it has no mind.
    #[serde(default)]
    pub mind: Option<serde_yaml::Value>,
    /// Its dialogues, as written; each character gets a copy.
    #[serde(default)]
    pub dialogues: Vec<serde_yaml::Value>,
}

const TEMPLATE_FORMAT: u32 = 1;

impl TemplateFile {
    pub fn parse(yaml: &str) -> Result<Self> {
        let t: Self = serde_yaml::from_str(yaml)?;
        if t.format_version != TEMPLATE_FORMAT {
            return Err(NpcError::BadRequest(format!(
                "template format_version {} is not supported (this client reads {TEMPLATE_FORMAT})",
                t.format_version
            )));
        }
        Ok(t)
    }

    /// Each part is checked as the client would load it.
    pub fn check(&self) -> Result<()> {
        let text = |v: &serde_yaml::Value| serde_yaml::to_string(v).map_err(NpcError::from);
        super::definition::Definition::parse(&text(&self.definition)?)
            .map_err(|e| NpcError::BadRequest(format!("its definition: {e}")))?;
        if let Some(m) = &self.mind {
            Mind::parse(&text(m)?).map_err(|e| NpcError::BadRequest(format!("its mind: {e}")))?;
        }
        for d in &self.dialogues {
            Dialogue::parse(&text(d)?).map_err(|e| NpcError::BadRequest(format!("a dialogue: {e}")))?;
        }
        Ok(())
    }

    /// A shipped definition with the mind and dialogues it names, as a template.
    fn shipped(cfg: &ClientConfig, definition: &str) -> Option<Self> {
        let def = super::definition::Definition::parse(definition).ok()?;
        let read = |kind: Kind, name: &str| templates(cfg, kind).into_iter().find(|(n, _)| n == name).map(|(_, y)| y);
        let tree = |yaml: &str| serde_yaml::from_str::<serde_yaml::Value>(yaml).ok();
        let mind_yaml = def.mind.as_deref().and_then(|m| read(Kind::Mind, m));
        let mut names = def.dialogues.clone();
        if let Some(m) = mind_yaml.as_deref().and_then(|y| Mind::parse(y).ok()) {
            names.extend(m.dialogues.into_iter().filter(|d| !def.dialogues.contains(d)));
        }
        Some(Self {
            format_version: TEMPLATE_FORMAT,
            title: Some(def.name.clone()),
            description: def.llm.as_ref().and_then(|l| l.persona.clone()),
            definition: tree(definition)?,
            mind: mind_yaml.as_deref().and_then(tree),
            dialogues: names.iter().filter_map(|d| read(Kind::Dialogue, d)).filter_map(|y| tree(&y)).collect(),
        })
    }
}

/// The shipped templates of a kind: `(name, yaml)`.
pub fn templates(cfg: &ClientConfig, kind: Kind) -> Vec<(String, String)> {
    let dir = match kind {
        Kind::Dialogue => cfg.dialogues.clone(),
        Kind::Mind => cfg.minds.clone(),
        Kind::Definition => cfg.definitions.clone(),
        // None is shipped: they are the narration's.
        Kind::Portrait => return Vec::new(),
        // One per shipped definition, with its mind and dialogues; and those written whole (`config/templates/`).
        Kind::Template => {
            let of = |(name, yaml): (String, String)| {
                let t = TemplateFile::shipped(cfg, &yaml)?;
                Some((name, serde_yaml::to_string(&t).ok()?))
            };
            let whole = yaml_files(&cfg.definitions.with_file_name("templates"));
            let mut all: Vec<_> = templates(cfg, Kind::Definition).into_iter().filter_map(of).chain(whole).collect();
            all.sort();
            return all;
        }
    };
    let mut out = yaml_files(&dir);
    if kind == Kind::Dialogue {
        // Its id names it.
        out = out.into_iter().filter_map(|(_, y)| Some((Dialogue::parse(&y).ok()?.id, y))).collect();
        out.sort();
    }
    out
}

/// The YAML files of a folder: `(name, text)`.
fn yaml_files(dir: &std::path::Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let read = |e: std::fs::DirEntry| {
        let path = e.path();
        (path.extension()?.to_str()? == "yaml").then_some(())?;
        Some((path.file_stem()?.to_str()?.to_string(), std::fs::read_to_string(&path).ok()?))
    };
    let mut out: Vec<(String, String)> = entries.flatten().filter_map(read).collect();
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

/// The portraits kept, at start.
pub async fn portraits(store: &Store) -> Result<HashMap<String, Arc<super::portrait::Portrait>>> {
    let mut out = HashMap::new();
    for v in store.latest(Kind::Portrait.key()).await? {
        match v.yaml.as_deref().map(super::portrait::Portrait::parse) {
            Some(Ok(p)) => {
                out.insert(v.name, Arc::new(p));
            }
            Some(Err(e)) => warn!(portrait = %v.name, error = %e, "kept portrait no longer valid; skipped"),
            None => {}
        }
    }
    Ok(out)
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
        Kind::Portrait => {
            let p = text.as_deref().map(super::portrait::Portrait::parse).transpose()?;
            let mut all = shared.board.portraits.write().unwrap();
            match p {
                Some(p) => all.insert(name.to_string(), Arc::new(p)),
                None => all.remove(name),
            };
        }
        // Read at the next start; a template is never played.
        Kind::Definition | Kind::Template => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIALOGUE: &str = "format_version: 1\nid: accueil\nstart: { match: [bonjour], node: a }\nnodes:\n  a: { say: \"Salut !\", end: true }\n";

    #[test]
    fn each_shipped_definition_is_a_template_with_its_mind_and_dialogues() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config");
        let mut cfg = ClientConfig::reaching(vec![], String::new(), false);
        cfg.minds = root.join("minds");
        cfg.dialogues = root.join("dialogues");
        cfg.definitions = root.join("client");
        let all = templates(&cfg, Kind::Template);
        assert_eq!(all.len(), templates(&cfg, Kind::Definition).len() + 6, "and those written whole");
        for (name, yaml) in &all {
            check(Kind::Template, name, yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let guide = TemplateFile::parse(&all.iter().find(|(n, _)| n == "guide").unwrap().1).unwrap();
        assert_eq!(guide.dialogues.len(), 1, "its village_guide");
        assert!(guide.description.is_some());
    }

    /// Those drawn from the lore answer with no model at all, and know something of the world.
    #[test]
    fn the_templates_of_the_lore_talk_without_a_model() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config");
        let lore = crate::llm::lore::load_dir(&root.join("lore")).unwrap();
        let written = yaml_files(&root.join("templates"));
        assert_eq!(written.len(), 6);
        for (name, yaml) in written {
            let t = TemplateFile::parse(&yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(t.title.is_some() && t.description.is_some(), "{name}");
            let def =
                super::super::definition::Definition::parse(&serde_yaml::to_string(&t.definition).unwrap()).unwrap();
            for d in &t.dialogues {
                let f: crate::dialogue::DialogueFile = serde_yaml::from_value(d.clone()).unwrap();
                assert!(def.dialogues.contains(&f.id), "{name}: {} is nobody's", f.id);
                assert!(f.barks.contains_key("greeting") && f.nodes.values().all(|n| n.say.is_some()), "{name}");
                let said = f.start.words[0].clone();
                let mut talks = crate::dialogue::Dialogues::new(vec![Dialogue::from_file(f).unwrap()]);
                let now = std::time::Instant::now();
                assert!(matches!(
                    talks.heard("p", &said, now, &Default::default()),
                    crate::dialogue::Outcome::Reply { .. }
                ));
            }
            for tag in &def.llm.unwrap().knowledge {
                assert!(lore.iter().any(|p| p.shippable() && p.tags.contains(tag)), "{name}: no lore on « {tag} »");
            }
        }
    }

    #[test]
    fn a_template_is_refused_when_a_part_is() {
        let ok = format!(
            "format_version: 1\ntitle: Garde\ndefinition: {{ format_version: 1, name: Zoé Vernier, action_profile: [take_a_walk] }}\ndialogues:\n  - {}\n",
            serde_json::to_string(&serde_yaml::from_str::<serde_json::Value>(DIALOGUE).unwrap()).unwrap()
        );
        assert!(check(Kind::Template, "garde", &ok).is_ok(), "{:?}", check(Kind::Template, "garde", &ok));
        let bad = "format_version: 1\ndefinition: { format_version: 1, name: Zoé, bogus: 1 }\n";
        assert!(check(Kind::Template, "garde", bad).is_err());
        assert!(check(Kind::Template, "garde", "format_version: 2\ndefinition: {}\n").is_err());
    }

    #[test]
    fn a_behaviour_is_checked_under_its_own_name() {
        assert!(check(Kind::Dialogue, "accueil", DIALOGUE).is_ok());
        assert!(check(Kind::Dialogue, "autre", DIALOGUE).is_err(), "its id names it");
        assert!(check(Kind::Dialogue, "accueil", "format_version: 1\nid: accueil").is_err());
        assert!(check(Kind::Dialogue, "a b", DIALOGUE).is_err(), "a name without spaces");
        assert!(Kind::parse("dialogues").is_ok() && Kind::parse("scripts").is_err());
    }
}
