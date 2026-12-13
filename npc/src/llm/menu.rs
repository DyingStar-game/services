//! R8: the actions that can be done now, numbered; the model answers with a number.
//!
//! A small model (≈ 4 B) picks badly in a free list of tools: a tool that does not fit, a target
//! it invents. Here the harness enumerates what is really possible this turn from the same
//! `ValidationContext` the validator uses (each place, each promise, each seat), and the model
//! only answers `{"choice": N, "text": …}`. The choice is turned back into the usual `RawTurn`,
//! which goes through `validate` unchanged: the menu narrows what the model may say, it grants
//! nothing the validator would refuse.

use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    tools::{extract_json, RawTurn, ToolKind},
    validate::ValidationContext,
};

/// One line of the menu: a tool and what is fixed about it (the target, the seat).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuOption {
    pub tool: ToolKind,
    pub place_id: Option<String>,
    pub goal: Option<String>,
    pub seat: Option<&'static str>,
    pub emote: Option<&'static str>,
}

impl MenuOption {
    fn of(tool: ToolKind) -> Self {
        Self { tool, place_id: None, goal: None, seat: None, emote: None }
    }

    /// The line the model reads, after its number.
    pub fn line(&self) -> String {
        let target = self
            .place_id
            .as_deref()
            .or(self.goal.as_deref())
            .or(self.seat)
            .or(self.emote)
            .map_or_else(String::new, |t| format!(" `{t}`"));
        format!("{}{} : {}", self.tool.name(), target, short(self.tool))
    }
}

/// What the tool does, from its help line: the part after the name, up to the first `;`.
fn short(tool: ToolKind) -> &'static str {
    let help = tool.help();
    let after = help.split_once(" : ").map_or(help, |(_, d)| d);
    after.split(" ; ").next().unwrap_or(after).trim_end_matches('.')
}

/// Every action possible now, in the order of the allowed tools. A tool that needs a target gives
/// one line per target; a tool with no target left gives none.
pub fn options(ctx: &ValidationContext) -> Vec<MenuOption> {
    let mut out = Vec::new();
    for &tool in &ctx.allowed_tools {
        match tool {
            ToolKind::GoToPlace => {
                out.extend(ctx.places.iter().map(|p| MenuOption { place_id: Some(p.clone()), ..MenuOption::of(tool) }))
            }
            ToolKind::DriveTo => out.extend(
                ctx.drive_places.iter().map(|p| MenuOption { place_id: Some(p.clone()), ..MenuOption::of(tool) }),
            ),
            ToolKind::Promise => {
                out.extend(ctx.promises.iter().map(|g| MenuOption { goal: Some(g.clone()), ..MenuOption::of(tool) }))
            }
            ToolKind::Renounce => {
                out.extend(ctx.pending.iter().map(|g| MenuOption { goal: Some(g.clone()), ..MenuOption::of(tool) }))
            }
            ToolKind::EnterVehicle => {
                out.extend(["driver", "passenger"].map(|s| MenuOption { seat: Some(s), ..MenuOption::of(tool) }))
            }
            ToolKind::Emote => {
                out.extend(crate::gateway::act::EMOTES.map(|e| MenuOption { emote: Some(e), ..MenuOption::of(tool) }))
            }
            ToolKind::Pay if ctx.max_pay == 0 => {}
            _ => out.push(MenuOption::of(tool)),
        }
    }
    out
}

/// The numbered list, one option per line.
pub fn render(options: &[MenuOption]) -> String {
    options.iter().enumerate().map(|(i, o)| format!("{}. {}", i + 1, o.line())).collect::<Vec<_>>().join("\n")
}

/// The JSON schema of the answer: the number is bounded by the menu, so no other action is decodable.
pub fn schema(ctx: &ValidationContext, len: usize) -> Value {
    let mut props = json!({
        "choice": { "type": "integer", "minimum": 1, "maximum": len.max(1) },
        "text": { "type": "string", "maxLength": ctx.max_text_chars },
        "reason": { "type": "string", "maxLength": 200 }
    });
    if ctx.allowed_tools.contains(&ToolKind::Wait) {
        props["seconds"] = json!({ "type": "integer", "minimum": ctx.wait_range.0, "maximum": ctx.wait_range.1 });
    }
    if ctx.allowed_tools.contains(&ToolKind::Pay) {
        props["amount"] = json!({ "type": "integer", "minimum": 1, "maximum": ctx.max_pay.max(1) });
    }
    if ctx.allowed_tools.contains(&ToolKind::Remember) {
        props["note"] = json!({ "type": "string", "maxLength": super::memory::MAX_NOTE_CHARS });
        props["importance"] = json!({ "type": "integer", "minimum": 1, "maximum": 5 });
    }
    json!({ "type": "object", "properties": props, "required": ["choice"], "additionalProperties": false })
}

/// The answer: a number, and what the chosen action takes besides.
#[derive(Debug, Deserialize)]
struct Choice {
    #[serde(deserialize_with = "number")]
    choice: Option<i64>,
    #[serde(flatten)]
    rest: serde_json::Map<String, Value>,
}

fn number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) => s.trim().trim_end_matches('.').parse().ok(),
        _ => None,
    })
}

/// Read the answer against the menu: the chosen option becomes the turn the validator knows.
pub fn parse_choice(raw: &str, options: &[MenuOption]) -> Result<RawTurn, String> {
    let json = extract_json(raw).ok_or_else(|| "aucun objet JSON dans la réponse".to_string())?;
    let c: Choice = serde_json::from_str(json).map_err(|e| format!("JSON non conforme : {e}"))?;
    let n = c.choice.ok_or_else(|| "`choice` doit être le numéro d'une option".to_string())?;
    let opt = usize::try_from(n)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| options.get(i))
        .ok_or_else(|| format!("l'option {n} n'existe pas (de 1 à {})", options.len()))?;
    // The fields the answer carries are those of a normal turn; the option fixes the rest.
    let mut fields = c.rest;
    fields.insert("tool".into(), json!(opt.tool.name()));
    if let Some(p) = &opt.place_id {
        fields.insert("place_id".into(), json!(p));
    }
    if let Some(g) = &opt.goal {
        fields.insert("goal".into(), json!(g));
    }
    if let Some(s) = opt.seat {
        fields.insert("seat".into(), json!(s));
    }
    if let Some(e) = opt.emote {
        fields.insert("emote".into(), json!(e));
    }
    serde_json::from_value(Value::Object(fields)).map_err(|e| format!("JSON non conforme : {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ValidationContext {
        ValidationContext {
            allowed_tools: vec![
                ToolKind::Say,
                ToolKind::GoToPlace,
                ToolKind::EnterVehicle,
                ToolKind::Pay,
                ToolKind::NoOp,
            ],
            places: vec!["puits".into(), "port".into()],
            ..Default::default()
        }
    }

    #[test]
    fn a_tool_with_targets_gives_one_line_per_target_and_a_closed_tool_none() {
        let o = options(&ctx());
        let names: Vec<String> =
            o.iter().map(MenuOption::line).map(|l| l.split(" : ").next().unwrap().to_string()).collect();
        assert_eq!(
            names,
            [
                "say",
                "go_to_place `puits`",
                "go_to_place `port`",
                "enter_vehicle `driver`",
                "enter_vehicle `passenger`",
                "no_op"
            ],
            "pay is absent: no gift is possible (max_pay 0)"
        );
        let none = ValidationContext { allowed_tools: vec![ToolKind::GoToPlace], ..Default::default() };
        assert!(options(&none).is_empty(), "no known place, no walking");
    }

    #[test]
    fn the_menu_is_numbered_from_one() {
        let r = render(&options(&ctx()));
        assert!(r.starts_with("1. say : "), "{r}");
        assert!(r.contains("\n3. go_to_place `port` : "), "{r}");
    }

    #[test]
    fn a_choice_becomes_the_turn_the_validator_knows() {
        let o = options(&ctx());
        let t = parse_choice(r#"{"choice":3,"text":"Suis-moi."}"#, &o).unwrap();
        assert_eq!(
            (t.tool.as_str(), t.place_id.as_deref(), t.text.as_deref()),
            ("go_to_place", Some("port"), Some("Suis-moi."))
        );
        let t = parse_choice(r#"{"choice":"5"}"#, &o).unwrap();
        assert_eq!(
            (t.tool.as_str(), t.seat.as_deref()),
            ("enter_vehicle", Some("passenger")),
            "a number in a string is read"
        );
    }

    #[test]
    fn an_option_that_does_not_exist_is_refused_with_the_range() {
        let o = options(&ctx());
        for bad in [r#"{"choice":0}"#, r#"{"choice":9}"#, r#"{"choice":-1}"#] {
            let e = parse_choice(bad, &o).unwrap_err();
            assert!(e.contains("de 1 à 6"), "{e}");
        }
        assert!(parse_choice(r#"{"text":"sans numéro"}"#, &o).is_err());
        assert!(parse_choice(r#"{"tool":"say"}"#, &o).is_err(), "the model must choose by number, not name a tool");
    }

    #[test]
    fn the_schema_bounds_the_number_by_the_menu() {
        let s = schema(&ctx(), 6);
        assert_eq!(s["properties"]["choice"]["maximum"], 6);
        assert_eq!(s["required"], json!(["choice"]));
        assert!(s["properties"].get("amount").is_some() && s["properties"].get("seconds").is_none());
    }
}
