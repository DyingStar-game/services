//! Contrat d'outils : liste fermée, schéma JSON, parsing strict.
//!
//! Le modèle répond par **un** objet JSON plat (`RawTurn`). Un schéma plat,
//! sans `oneOf`, est décodé de façon fiable par Ollama et LM Studio
//! (grammaire llama.cpp) même avec de petits modèles ; la cohérence
//! outil ↔ champs est vérifiée ensuite par `validate`.

use serde::Deserialize;
use serde_json::{json, Value};

use super::validate::ValidationContext;

/// Un outil exposable au modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Say,
    GoToPlace,
    Wait,
    NoOp,
    Remember,
    Stop,
    Follow,
    EnterVehicle,
    ExitVehicle,
    StartEngine,
    StopEngine,
    DriveTo,
    /// Dire ce que Social sait du PNJ (corporation, groupe, réputation).
    SocialStatus,
    /// Dire le solde du PNJ.
    Wallet,
    /// Donner de l'argent à un joueur proche (plafonné, voir `LlmConfig::pay_max`).
    Pay,
    /// S'engager envers le joueur qui parle sur un but de son esprit (`docs/NPC_CERVEAU.md`) :
    /// le modèle propose, l'esprit fera quand ses besoins le permettront.
    Promise,
    /// Se dédire d'une promesse en cours.
    Renounce,
    /// Devenir ami (Social) avec le joueur qui parle.
    Befriend,
    /// Faire un geste de la roue d'émotes du jeu (oui, non, surprise, joie, tristesse, colère…), vu de tous.
    Emote,
}

impl ToolKind {
    pub const ALL: [ToolKind; 19] = [
        Self::Say,
        Self::GoToPlace,
        Self::Wait,
        Self::NoOp,
        Self::Remember,
        Self::Stop,
        Self::Follow,
        Self::EnterVehicle,
        Self::ExitVehicle,
        Self::StartEngine,
        Self::StopEngine,
        Self::DriveTo,
        Self::SocialStatus,
        Self::Wallet,
        Self::Pay,
        Self::Promise,
        Self::Renounce,
        Self::Befriend,
        Self::Emote,
    ];

    /// Outils véhicule : capacité de base de tout PNJ (voir `LlmConfig::vehicle`).
    pub const VEHICLE: [ToolKind; 5] =
        [Self::EnterVehicle, Self::ExitVehicle, Self::StartEngine, Self::StopEngine, Self::DriveTo];

    pub fn name(self) -> &'static str {
        match self {
            Self::Say => "say",
            Self::GoToPlace => "go_to_place",
            Self::Wait => "wait",
            Self::NoOp => "no_op",
            Self::Remember => "remember",
            Self::Stop => "stop",
            Self::Follow => "follow",
            Self::EnterVehicle => "enter_vehicle",
            Self::ExitVehicle => "exit_vehicle",
            Self::StartEngine => "start_engine",
            Self::StopEngine => "stop_engine",
            Self::DriveTo => "drive_to",
            Self::SocialStatus => "social_status",
            Self::Wallet => "wallet",
            Self::Pay => "pay",
            Self::Promise => "promise",
            Self::Renounce => "renounce",
            Self::Befriend => "befriend",
            Self::Emote => "emote",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Une ligne d'aide pour le prompt système.
    pub fn help(self) -> &'static str {
        match self {
            Self::Say => "say : dire une courte réplique à un joueur proche (champs `text`, `to`)",
            Self::GoToPlace => "go_to_place : marcher jusqu'à un lieu de la liste (`place_id`) ; `text` : une courte phrase en partant. Le dire sans l'outil ne te fait pas bouger",
            Self::Wait => "wait : attendre sur place (champ `seconds`)",
            Self::NoOp => "no_op : ne rien faire",
            Self::EnterVehicle => "enter_vehicle : monter dans le véhicule en vue (tu t'en approches seul si besoin) ; `seat` : `driver` (défaut) ou `passenger` pour monter à côté ; `text` : une phrase en même temps",
            Self::DriveTo => "drive_to : conduire le véhicule par la route jusqu'à une destination de la liste (`place_id`) ; `text` : une phrase en partant. Tu te gares et tu descends à l'arrivée",
            Self::StartEngine => "start_engine : démarrer le moteur du véhicule que tu conduis, quand on te demande de démarrer (`text` pour dire une phrase)",
            Self::StopEngine => "stop_engine : couper le moteur du véhicule que tu conduis (`text` pour dire une phrase)",
            Self::ExitVehicle => "exit_vehicle : descendre du véhicule où tu es assis (`text` pour dire une phrase)",
            Self::Stop => "stop : t'arrêter sur place et cesser de marcher ou de suivre, quand on te dit d'arrêter, de rester là ou de ne plus bouger",
            Self::Follow => "follow : te mettre à suivre le joueur qui te parle, quand il te demande de le suivre ou de venir avec lui",
            Self::SocialStatus => "social_status : consulter tes appartenances (corporation, groupe, réputation) quand on te demande qui tu es, où tu travailles ou ce qu'on pense de toi ; tu en parles ensuite",
            Self::Wallet => "wallet : consulter ton solde quand on te demande combien tu as ; tu en parles ensuite",
            Self::Pay => "pay : donner de l'argent au joueur qui te parle, seulement s'il te le demande et si tu es d'accord (champ `amount`, entier > 0)",
            Self::Remember => "remember : retenir une information utile pour plus tard, sans rien dire (champ `note`)",
            Self::Emote => "emote : faire un geste que tous voient, sans parler (champ `emote` : yes, no, surprise, celebration, crying, rage, dance, drink) ; `text` : une phrase en même temps",
            Self::Befriend => "befriend : devenir ami avec le joueur qui te parle (tu acceptes sa demande s'il t'en a fait une, sinon tu lui proposes ton amitié), seulement si tu le veux vraiment ; `text` : ce que tu lui dis",
            Self::Renounce => "renounce : te dédire d'une de tes promesses en cours (`goal`), si tu ne peux ou ne veux plus la tenir ; `text` : ce que tu dis au joueur, honnêtement",
            Self::Promise => "promise : t'engager envers le joueur qui te parle à faire l'une des choses de la liste de tes engagements possibles (`goal`, et `place_id` si un lieu est en jeu) ; `text` : ce que tu lui réponds. Tu le feras quand tes besoins et ton service le permettront, pas forcément tout de suite : ne promets pas de le faire à l'instant. Si le joueur donne un délai (minutes, heures, jours), mets-le dans `in_minutes` (minutes) ou `in_days` (jours) : tu n'iras pas avant",
        }
    }
}

/// Sortie brute du modèle, avant toute validation.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct RawTurn {
    pub tool: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub place_id: Option<String>,
    /// Les petits modèles écrivent parfois `5.0` ou `"5"` ; on accepte les deux.
    #[serde(default, deserialize_with = "lenient_number")]
    pub seconds: Option<f64>,
    /// Journalisé, jamais montré au joueur.
    #[serde(default)]
    pub reason: Option<String>,
    /// Souvenir à écrire, avec n'importe quel outil (outil `remember` autorisé).
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default, deserialize_with = "lenient_number")]
    pub importance: Option<f64>,
    /// `enter_vehicle` : `driver` (défaut) ou `passenger`.
    #[serde(default)]
    pub seat: Option<String>,
    /// `emote` : le geste à faire (`gateway::act::EMOTES`).
    #[serde(default)]
    pub emote: Option<String>,
    /// `pay` : montant à donner.
    #[serde(default, deserialize_with = "lenient_number")]
    pub amount: Option<f64>,
    /// `promise` : le but de l'esprit sur lequel le PNJ s'engage.
    #[serde(default)]
    pub goal: Option<String>,
    /// `promise` : dans combien de minutes tenir l'engagement (absent : dès que possible).
    #[serde(default, deserialize_with = "lenient_number")]
    pub in_minutes: Option<f64>,
    /// `promise` : dans combien de jours (« reviens dans trois jours »), en plus des minutes.
    #[serde(default, deserialize_with = "lenient_number")]
    pub in_days: Option<f64>,
}

fn lenient_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    })
}

/// Intention validée : seule forme que le reste du service accepte du modèle.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    Say {
        to: String,
        text: String,
    },
    /// `say` : phrase dite en partant (validée comme une réplique), si le modèle en a donné une.
    GoToPlace {
        place_id: String,
        say: Option<String>,
    },
    Wait {
        seconds: u32,
    },
    NoOp,
    /// Rien à faire sur le moment : la note du tour est l'effet.
    Remember,
    /// S'arrêter net (trajet et suivi coupés).
    Stop,
    /// Suivre l'interlocuteur.
    Follow,
    /// Monter dans le véhicule en vue ; `say` : phrase dite en même temps.
    EnterVehicle {
        say: Option<String>,
        passenger: bool,
    },
    /// Descendre du véhicule ; `say` : phrase dite en même temps.
    ExitVehicle {
        say: Option<String>,
    },
    /// Allumer le moteur du véhicule conduit.
    StartEngine {
        say: Option<String>,
    },
    /// Couper le moteur du véhicule conduit.
    StopEngine {
        say: Option<String>,
    },
    /// Conduire jusqu'à la destination `place_id` (village d'usines).
    DriveTo {
        place_id: String,
        say: Option<String>,
    },
    /// Consulter Social puis le dire.
    SocialStatus,
    /// Consulter son solde puis le dire.
    Wallet,
    /// Donner `amount` au joueur `to` (déjà validé : proche, montant plafonné).
    Pay {
        to: String,
        amount: u64,
        say: Option<String>,
    },
    /// S'engager envers `to` sur le but `goal` de l'esprit, au lieu `place_id` s'il y en a un.
    Promise {
        to: String,
        goal: String,
        place_id: Option<String>,
        /// Not before this many minutes (a meeting « in ten minutes »); `None`: as soon as possible.
        in_minutes: Option<u32>,
        say: Option<String>,
    },
    /// Se dédire de la promesse portant sur `goal`.
    Renounce {
        goal: String,
        say: Option<String>,
    },
    /// Devenir ami avec `to`.
    Befriend {
        to: String,
        say: Option<String>,
    },
    /// Un geste de la roue d'émotes du jeu (`gateway::act::EMOTES`).
    Emote {
        emote: String,
        say: Option<String>,
    },
}

impl Intent {
    pub fn tool(&self) -> ToolKind {
        match self {
            Self::Say { .. } => ToolKind::Say,
            Self::GoToPlace { .. } => ToolKind::GoToPlace,
            Self::Wait { .. } => ToolKind::Wait,
            Self::NoOp => ToolKind::NoOp,
            Self::Remember => ToolKind::Remember,
            Self::Stop => ToolKind::Stop,
            Self::Follow => ToolKind::Follow,
            Self::EnterVehicle { .. } => ToolKind::EnterVehicle,
            Self::ExitVehicle { .. } => ToolKind::ExitVehicle,
            Self::StartEngine { .. } => ToolKind::StartEngine,
            Self::StopEngine { .. } => ToolKind::StopEngine,
            Self::DriveTo { .. } => ToolKind::DriveTo,
            Self::SocialStatus => ToolKind::SocialStatus,
            Self::Wallet => ToolKind::Wallet,
            Self::Pay { .. } => ToolKind::Pay,
            Self::Promise { .. } => ToolKind::Promise,
            Self::Renounce { .. } => ToolKind::Renounce,
            Self::Befriend { .. } => ToolKind::Befriend,
            Self::Emote { .. } => ToolKind::Emote,
        }
    }
}

/// Extrait l'objet JSON d'une sortie de modèle : retire les blocs de réflexion
/// (`<think>…</think>`) et les clôtures Markdown, puis prend le premier objet
/// `{…}` équilibré. Les petits modèles enrobent souvent leur JSON.
pub fn extract_json(raw: &str) -> Option<&str> {
    let mut s = raw;
    if let Some(end) = s.rfind("</think>") {
        s = &s[end + "</think>".len()..];
    }
    let start = s.find('{')?;
    let bytes = s.as_bytes();
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[start..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parsing strict d'une sortie de modèle.
pub fn parse_turn(raw: &str) -> Result<RawTurn, String> {
    let json = extract_json(raw).ok_or_else(|| "aucun objet JSON dans la réponse".to_string())?;
    serde_json::from_str(json).map_err(|e| format!("JSON non conforme : {e}"))
}

/// Schéma JSON de la réponse, dérivé de la liste fermée du tour : un outil
/// absent du contexte n'est même pas décodable (`enum`), et `place_id` ne peut
/// valoir qu'un lieu connu.
pub fn response_schema(ctx: &ValidationContext) -> Value {
    let tools: Vec<&str> = ctx.allowed_tools.iter().map(|t| t.name()).collect();
    // `place_id` désigne un lieu où marcher (`go_to_place`) ou une destination où
    // conduire (`drive_to`) : l'union des deux, chacun validé par son outil.
    let mut place = json!({ "type": "string" });
    let all: Vec<&String> = ctx.places.iter().chain(&ctx.drive_places).collect();
    if !all.is_empty() {
        place["enum"] = json!(all);
    }
    let mut schema = json!({
        "type": "object",
        "properties": {
            "tool": { "type": "string", "enum": tools },
            "text": { "type": "string", "maxLength": ctx.max_text_chars },
            "to": { "type": "string" },
            "place_id": place,
            "seconds": { "type": "integer", "minimum": ctx.wait_range.0, "maximum": ctx.wait_range.1 },
            "reason": { "type": "string", "maxLength": 200 }
        },
        "required": ["tool"],
        "additionalProperties": false
    });
    if ctx.allowed_tools.contains(&ToolKind::EnterVehicle) {
        schema["properties"]["seat"] = json!({ "type": "string", "enum": ["driver", "passenger"] });
    }
    if ctx.allowed_tools.contains(&ToolKind::Emote) {
        schema["properties"]["emote"] = json!({ "type": "string", "enum": crate::gateway::act::EMOTES });
    }
    if ctx.allowed_tools.contains(&ToolKind::Pay) {
        schema["properties"]["amount"] = json!({ "type": "integer", "minimum": 1, "maximum": ctx.max_pay.max(1) });
    }
    let goals: Vec<&String> =
        match (ctx.allowed_tools.contains(&ToolKind::Promise), ctx.allowed_tools.contains(&ToolKind::Renounce)) {
            (false, false) => Vec::new(),
            (p, r) => ctx.promises.iter().filter(|_| p).chain(ctx.pending.iter().filter(|_| r)).collect(),
        };
    if !goals.is_empty() {
        schema["properties"]["goal"] = json!({ "type": "string", "enum": goals });
        if ctx.allowed_tools.contains(&ToolKind::Promise) {
            schema["properties"]["in_minutes"] = json!({ "type": "integer", "minimum": 0, "maximum": 1440 });
            schema["properties"]["in_days"] = json!({ "type": "integer", "minimum": 0, "maximum": 30 });
        }
    }
    if ctx.allowed_tools.contains(&ToolKind::Remember) {
        schema["properties"]["note"] = json!({ "type": "string", "maxLength": super::memory::MAX_NOTE_CHARS });
        schema["properties"]["importance"] = json!({ "type": "integer", "minimum": 1, "maximum": 5 });
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_plain_and_wrapped_json() {
        assert_eq!(extract_json(r#"{"tool":"no_op"}"#), Some(r#"{"tool":"no_op"}"#));
        let fenced = "Voici :\n```json\n{\"tool\":\"say\",\"text\":\"a } b\"}\n```";
        assert_eq!(extract_json(fenced), Some(r#"{"tool":"say","text":"a } b"}"#));
        let thinking = "<think>je pense à {autre chose}</think>{\"tool\":\"wait\"}";
        assert_eq!(extract_json(thinking), Some(r#"{"tool":"wait"}"#));
        assert_eq!(extract_json("pas de json"), None);
        assert_eq!(extract_json(r#"{"tool":"say""#), None, "objet non refermé");
    }

    #[test]
    fn parses_turn_leniently_on_seconds_only() {
        let t = parse_turn(r#"{"tool":"wait","seconds":"5"}"#).unwrap();
        assert_eq!(t.seconds, Some(5.0));
        let t = parse_turn(r#"{"tool":"wait","seconds":7.0,"extra":1}"#).unwrap();
        assert_eq!(t.seconds, Some(7.0));
        assert!(parse_turn(r#"{"text":"sans outil"}"#).is_err());
        assert!(parse_turn("[1,2]").is_err());
    }

    #[test]
    fn no_tool_help_hands_the_model_a_sentence_to_parrot() {
        // Un petit modèle recopie les exemples de phrases : l'aide n'en contient aucune.
        for k in ToolKind::ALL {
            assert!(!k.help().contains('«'), "{} donne une phrase en exemple : {}", k.name(), k.help());
        }
    }

    #[test]
    fn tool_names_round_trip() {
        for k in ToolKind::ALL {
            assert_eq!(ToolKind::parse(k.name()), Some(k));
        }
        assert_eq!(ToolKind::parse("fly"), None);
    }

    #[test]
    fn schema_lists_only_allowed_tools_and_places() {
        let ctx = ValidationContext {
            allowed_tools: vec![ToolKind::Say, ToolKind::GoToPlace],
            places: vec!["home".into(), "work".into()],
            ..ValidationContext::default()
        };
        let s = response_schema(&ctx);
        assert_eq!(s["properties"]["tool"]["enum"], json!(["say", "go_to_place"]));
        assert_eq!(s["properties"]["place_id"]["enum"], json!(["home", "work"]));
        assert_eq!(s["required"], json!(["tool"]));
    }
}
