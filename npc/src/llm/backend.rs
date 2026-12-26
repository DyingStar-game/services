//! Backend modèle : une interface, une implémentation compatible OpenAI
//! (`POST {base}/chat/completions`) qui couvre Ollama et LM Studio.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{LlmError, LlmSettings};

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub role: &'static str,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self { role: "system", content: content.into() }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: "user", content: content.into() }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: "assistant", content: content.into() }
    }
}

/// Une demande de complétion.
#[derive(Debug, Clone)]
pub struct ModelRequest {
    pub model: String,
    /// Le fournisseur qui sert ce modèle (`LLM_PROVIDERS`) ; `None` = `LLM_BASE_URL`.
    pub provider: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// `reasoning_effort` de l'API (`none`, `low`…) ; `None` = paramètre omis.
    pub reasoning_effort: Option<String>,
    /// Schéma JSON imposé à la sortie (décodage contraint).
    pub schema: Value,
    /// Who waits for it (`gate::HIGH`, `NORMAL`, `LOW`): the order of the queue in front of the model.
    pub priority: u8,
}

/// La réponse brute du modèle (à valider, jamais à croire).
#[derive(Debug, Clone)]
pub struct ModelOutput {
    pub content: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub latency: Duration,
}

#[async_trait]
pub trait ModelBackend: Send + Sync {
    async fn complete(&self, req: &ModelRequest) -> Result<ModelOutput, LlmError>;
}

/// LM Studio keeps the prompts it has read and takes 2 to 3 s to resume one after another was played in between,
/// where it reads one it never saw in 0.4 s (measured 2026-12-26, qwen3-4b on a GPU). An NPC alternates two prompts at
/// every line (understand, then answer), so each paid that twice. A prompt that follows a different one gets a first
/// line of its own, which leaves nothing to resume; the same prompt again keeps its line, and the cache in use.
/// LM Studio only (it signs its answers with `stats`): elsewhere the cache is a gain and nothing is added.
#[derive(Default)]
struct Slot {
    lm_studio: std::sync::atomic::AtomicBool,
    /// The system prompt last sent, and its first line.
    last: std::sync::Mutex<(String, String)>,
}

impl Slot {
    fn mark(&self, body: &mut Value) {
        if !self.lm_studio.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(system) = body["messages"][0]["content"].as_str().map(str::to_string) else { return };
        let mut last = self.last.lock().unwrap();
        if last.0 != system {
            *last = (system, format!("[{:08x}]", rand::random::<u32>()));
        }
        body["messages"][0]["content"] = json!(format!("{}\n{}", last.1, last.0));
    }
}

/// Client HTTP d'un serveur compatible OpenAI.
pub struct OpenAiBackend {
    client: Client,
    url: String,
    api_key: Option<String>,
    /// File d'attente : au plus `LLM_MAX_CONCURRENCY` requêtes en vol vers le serveur de modèle.
    gate: super::gate::Gate,
    slot: Slot,
}

impl OpenAiBackend {
    pub fn new(settings: &LlmSettings) -> Result<Self, LlmError> {
        Self::endpoint(&settings.base_url, settings.api_key.clone(), settings.timeout, settings.max_concurrency)
    }

    /// Un serveur compatible OpenAI : local (LM Studio, Ollama) ou en ligne (OpenRouter, Groq…).
    pub fn endpoint(
        base_url: &str,
        api_key: Option<String>,
        timeout: Duration,
        max_concurrency: usize,
    ) -> Result<Self, LlmError> {
        if base_url.trim().is_empty() {
            return Err(LlmError::Config("adresse du serveur de modèle vide".into()));
        }
        let client =
            Client::builder().timeout(timeout).build().map_err(|e| LlmError::Config(format!("client HTTP : {e}")))?;
        Ok(Self {
            client,
            url: format!("{}/chat/completions", base_url.trim_end_matches('/')),
            api_key,
            gate: super::gate::Gate::new(max_concurrency),
            slot: Slot::default(),
        })
    }

    /// Corps de la requête. `response_format: json_schema` est accepté par
    /// Ollama (≥ 0.5) et LM Studio ; il contraint le décodage, ce qui rend
    /// fiable la sortie JSON des petits modèles.
    fn body(req: &ModelRequest) -> Value {
        let mut body = json!({
            "model": req.model,
            "messages": req.messages.iter()
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect::<Vec<_>>(),
            "max_tokens": req.max_tokens,
            "temperature": req.temperature,
            "stream": false,
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": "npc_turn", "strict": true, "schema": req.schema }
            }
        });
        if let Some(effort) = &req.reasoning_effort {
            body["reasoning_effort"] = json!(effort);
        }
        body
    }
}

/// Chaque requête va au fournisseur qu'elle nomme ; sans nom, au serveur par défaut.
/// Chaque fournisseur a sa propre file (`max_concurrency`) : un PNJ servi en ligne
/// n'attend pas derrière les PNJ servis en local.
pub struct Router {
    pub default: std::sync::Arc<dyn ModelBackend>,
    pub named: std::collections::HashMap<String, std::sync::Arc<dyn ModelBackend>>,
}

#[async_trait]
impl ModelBackend for Router {
    async fn complete(&self, req: &ModelRequest) -> Result<ModelOutput, LlmError> {
        match req.provider.as_deref() {
            None | Some(super::DEFAULT_PROVIDER) => self.default.complete(req).await,
            Some(p) => match self.named.get(p) {
                Some(b) => b.complete(req).await,
                None => Err(LlmError::Config(format!("fournisseur de modèle inconnu : {p}"))),
            },
        }
    }
}

#[derive(Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<Usage>,
    /// Sent by LM Studio alone.
    #[serde(default)]
    stats: Option<Value>,
}
#[derive(Deserialize)]
struct Choice {
    message: Message,
}
#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    content: Option<String>,
}
#[derive(Deserialize)]
struct Usage {
    prompt_tokens: Option<u32>,
    completion_tokens: Option<u32>,
}

#[async_trait]
impl ModelBackend for OpenAiBackend {
    async fn complete(&self, req: &ModelRequest) -> Result<ModelOutput, LlmError> {
        // Le permis se rend aussi quand l'appelant abandonne (délai) : la file ne se bloque pas.
        let _slot = self.gate.acquire(req.priority).await;
        let started = Instant::now();
        let mut body = Self::body(req);
        self.slot.mark(&mut body);
        let mut http = self.client.post(&self.url).json(&body);
        if let Some(key) = &self.api_key {
            http = http.bearer_auth(key);
        }
        let resp = http.send().await.map_err(|e| {
            if e.is_timeout() {
                LlmError::Timeout
            } else {
                // `without_url` : l'URL interne du backend n'a pas à finir dans les journaux.
                LlmError::Http(e.without_url().to_string())
            }
        })?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(LlmError::Status { status: status.as_u16(), body: body.chars().take(300).collect() });
        }
        let parsed: ChatResponse = resp.json().await.map_err(|e| LlmError::BadResponse(e.without_url().to_string()))?;
        if parsed.stats.is_some() {
            self.slot.lm_studio.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .filter(|c| !c.trim().is_empty())
            .ok_or_else(|| {
                LlmError::BadResponse(
                    "aucun contenu dans choices[0] (modèle « raisonneur » à court de tokens ? \
                     voir llm.reasoning_effort et llm.max_tokens)"
                        .into(),
                )
            })?;
        Ok(ModelOutput {
            content,
            prompt_tokens: parsed.usage.as_ref().and_then(|u| u.prompt_tokens),
            completion_tokens: parsed.usage.as_ref().and_then(|u| u.completion_tokens),
            latency: started.elapsed(),
        })
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;

    /// Faux backend : rejoue des réponses (ou des erreurs) dans l'ordre et
    /// garde les requêtes reçues. Les requêtes d'**interprétation** (schéma `intents`)
    /// sont traitées à part : script d'intentions, ou oracle, ou panne simulée ; elles
    /// ne consomment pas le script des décisions et ne sont pas dans `seen`.
    pub struct FakeBackend {
        script: Mutex<VecDeque<Result<String, LlmError>>>,
        pub seen: Mutex<Vec<ModelRequest>>,
        pub delay: Duration,
        intent_script: Mutex<VecDeque<Vec<&'static str>>>,
        oracle: Option<fn(&str) -> Vec<&'static str>>,
        pub intent_fails: std::sync::atomic::AtomicBool,
        pub intent_seen: Mutex<Vec<ModelRequest>>,
    }

    impl FakeBackend {
        pub fn new(script: Vec<Result<String, LlmError>>) -> Self {
            Self {
                script: Mutex::new(script.into()),
                seen: Mutex::default(),
                delay: Duration::ZERO,
                intent_script: Mutex::default(),
                oracle: None,
                intent_fails: Default::default(),
                intent_seen: Mutex::default(),
            }
        }
        pub fn replying(texts: &[&str]) -> Self {
            Self::new(texts.iter().map(|t| Ok(t.to_string())).collect())
        }
        /// Interprétation par l'oracle à mots-clés (tests de `llm_turn`).
        pub fn with_oracle(mut self) -> Self {
            self.oracle = Some(keyword_oracle);
            self
        }
        /// Réponses d'interprétation scriptées (prioritaires sur l'oracle).
        pub fn with_intents(self, replies: &[&[&'static str]]) -> Self {
            *self.intent_script.lock().unwrap() = replies.iter().map(|r| r.to_vec()).collect();
            self
        }
        /// Nombre de décisions demandées (hors interprétations).
        pub fn calls(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
        pub fn intent_calls(&self) -> usize {
            self.intent_seen.lock().unwrap().len()
        }
    }

    /// Mots d'une réplique, en minuscules sans accents ni ponctuation.
    fn words(text: &str) -> Vec<String> {
        text.chars()
            .map(|c| match c.to_lowercase().next().unwrap_or(c) {
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'à' | 'â' | 'ä' => 'a',
                'î' | 'ï' => 'i',
                'ô' | 'ö' => 'o',
                'ù' | 'û' | 'ü' => 'u',
                c if c.is_alphanumeric() => c,
                _ => ' ',
            })
            .collect::<String>()
            .split_whitespace()
            .map(str::to_string)
            .collect()
    }

    const STOP_WORDS: [&str; 6] = ["arrete", "arretes", "arretez", "stop", "stoppe", "stoppez"];
    const STOP_PHRASES: [&str; 5] = ["ne bouge", "bouge plus", "bouge pas", "reste ici", "reste la"];

    const VEHICLE_NOUNS: [&str; 8] =
        ["camion", "camions", "vehicle", "vehicules", "voiture", "engin", "vaisseau", "truck"];
    const GO_WORDS: [&str; 22] = [
        "va",
        "vas",
        "aller",
        "allez",
        "allons",
        "emmene",
        "emmener",
        "emmenez",
        "amene",
        "amener",
        "montre",
        "montrer",
        "montrez",
        "guide",
        "guider",
        "accompagne",
        "approche",
        "retourne",
        "rentre",
        "go_home",
        "cherche",
        "trouve",
    ];
    const FOLLOW_WORDS: [&str; 6] = ["suis", "suivre", "suivez", "viens", "venez", "accompagne"];
    const ENTER_WORDS: [&str; 9] =
        ["monte", "montes", "monter", "montez", "embarque", "embarquer", "grimpe", "installe", "prends"];
    /// Ceux-ci ne veulent dire « monte » qu'avec un nom de véhicule (« rentre chez toi » est un trajet).
    const ENTER_WITH_NOUN: [&str; 6] = ["rentre", "go_home", "rentrez", "entre", "entrer", "entrez"];
    const DRIVE_WORDS: [&str; 7] = ["conduis", "conduire", "conduisez", "roule", "rouler", "roulez", "direction"];
    const EXIT_WORDS: [&str; 10] =
        ["descend", "descends", "descendre", "descendez", "sors", "sortir", "sortez", "quitte", "quittez", "dehors"];
    const START_WORDS: [&str; 7] = ["demarre", "demarrer", "demarrez", "allume", "allumer", "allumez", "contact"];
    const ENGINE_OFF_WORDS: [&str; 6] = ["coupe", "couper", "coupez", "eteins", "eteindre", "eteignez"];

    /// **Oracle de test** : simule l'interprète LLM avec des mots-clés, pour que les tests
    /// de `llm_turn` n'aient pas à scripter une réponse d'interprétation pour chaque
    /// phrase. Jamais utilisé en production : le code de production n'a aucune liste de
    /// mots, c'est le modèle qui comprend (voir `llm::intent`).
    pub fn keyword_oracle(text: &str) -> Vec<&'static str> {
        let w = words(text);
        let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
        let joined = format!(" {} ", w.join(" "));
        let noun = has(&VEHICLE_NOUNS);
        let in_vehicle = joined.contains(" dans ") && noun;
        let go = has(&GO_WORDS)
            || [" ou est ", " ou sont ", " ou se trouve", " ou se trouvent"].iter().any(|p| joined.contains(p));
        let stop = w.iter().any(|x| STOP_WORDS.contains(&x.as_str()))
            || STOP_PHRASES.iter().any(|p| joined.contains(&format!(" {p} ")));
        let flags = [
            ("stop", stop),
            ("go", go),
            ("drive", go || has(&DRIVE_WORDS)),
            ("follow", has(&FOLLOW_WORDS)),
            (
                "enter",
                has(&ENTER_WORDS)
                    || (has(&ENTER_WITH_NOUN) && noun)
                    || in_vehicle
                    || (has(&["prends", "prenez"]) && noun),
            ),
            ("exit", has(&EXIT_WORDS)),
            (
                "start_engine",
                has(&START_WORDS)
                    || (joined.contains(" moteur ")
                        && w.iter().any(|x| x.starts_with("demar") || x.starts_with("allum"))),
            ),
            (
                "stop_engine",
                has(&ENGINE_OFF_WORDS) && (noun || joined.contains(" moteur ") || joined.contains(" contact ")),
            ),
        ];
        flags.into_iter().filter(|(_, on)| *on).map(|(n, _)| n).collect()
    }

    /// Le texte du joueur dans une requête d'interprétation (entre les marques).
    fn player_text(req: &ModelRequest) -> String {
        let user = req.messages.last().map(|m| m.content.as_str()).unwrap_or_default();
        let start = user.rfind("<<JOUEUR>>\n").map(|i| i + "<<JOUEUR>>\n".len()).unwrap_or(0);
        let end = user.rfind("\n<<FIN>>").unwrap_or(user.len());
        user[start..end.max(start)].to_string()
    }

    #[async_trait]
    impl ModelBackend for FakeBackend {
        async fn complete(&self, req: &ModelRequest) -> Result<ModelOutput, LlmError> {
            let is_intent = req.schema["properties"].get("intents").is_some();
            let reply = |intents: Vec<&'static str>| {
                Ok(ModelOutput {
                    content: serde_json::json!({ "intents": intents }).to_string(),
                    prompt_tokens: Some(50),
                    completion_tokens: Some(8),
                    latency: Duration::ZERO,
                })
            };
            if is_intent {
                let scripted = self.intent_script.lock().unwrap().pop_front();
                if self.intent_fails.load(std::sync::atomic::Ordering::Relaxed) {
                    self.intent_seen.lock().unwrap().push(req.clone());
                    return Err(LlmError::Timeout);
                }
                if let Some(intents) = scripted {
                    self.intent_seen.lock().unwrap().push(req.clone());
                    return reply(intents);
                }
                if let Some(oracle) = self.oracle {
                    self.intent_seen.lock().unwrap().push(req.clone());
                    return reply(oracle(&player_text(req)));
                }
            }
            self.seen.lock().unwrap().push(req.clone());
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            self.script.lock().unwrap().pop_front().expect("FakeBackend : script épuisé").map(|content| ModelOutput {
                content,
                prompt_tokens: Some(100),
                completion_tokens: Some(20),
                latency: self.delay,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
    use tokio::net::TcpListener;

    use super::*;

    type Captured = Arc<Mutex<Vec<(Option<String>, Value)>>>;

    /// Serveur OpenAI factice sur un port libre ; renvoie `(status, body)` fixes.
    async fn serve(status: u16, body: Value) -> (String, Captured) {
        let captured: Captured = Arc::default();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                post(move |State(c): State<Captured>, headers: axum::http::HeaderMap, Json(req): Json<Value>| {
                    let body = body.clone();
                    async move {
                        let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
                        c.lock().unwrap().push((auth, req));
                        (StatusCode::from_u16(status).unwrap(), Json(body))
                    }
                }),
            )
            .with_state(captured.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, captured)
    }

    fn request() -> ModelRequest {
        ModelRequest {
            priority: crate::llm::gate::NORMAL,
            model: "qwen2.5:3b".into(),
            provider: None,
            messages: vec![ChatMessage::system("sys"), ChatMessage::user("usr")],
            max_tokens: 64,
            temperature: 0.3,
            reasoning_effort: Some("none".into()),
            schema: json!({"type": "object"}),
        }
    }

    fn settings(base: String) -> LlmSettings {
        LlmSettings { enabled: true, base_url: base, timeout: Duration::from_secs(2), ..Default::default() }
    }

    #[tokio::test]
    async fn sends_an_openai_request_and_reads_the_content() {
        let (base, seen) = serve(
            200,
            json!({
                "choices": [{ "message": { "role": "assistant", "content": "{\"tool\":\"no_op\"}" } }],
                "usage": { "prompt_tokens": 42, "completion_tokens": 7 }
            }),
        )
        .await;
        let backend = OpenAiBackend::new(&settings(base)).unwrap();
        let out = backend.complete(&request()).await.unwrap();
        assert_eq!(out.content, r#"{"tool":"no_op"}"#);
        assert_eq!((out.prompt_tokens, out.completion_tokens), (Some(42), Some(7)));

        let seen = seen.lock().unwrap();
        let (auth, body) = &seen[0];
        assert_eq!(*auth, None, "pas de clé = pas d'en-tête Authorization");
        assert_eq!(body["model"], "qwen2.5:3b");
        assert_eq!(body["stream"], false);
        assert_eq!(body["reasoning_effort"], "none");
        assert_eq!(body["messages"][1], json!({"role": "user", "content": "usr"}));
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert_eq!(body["response_format"]["json_schema"]["schema"], json!({"type": "object"}));
    }

    #[tokio::test]
    async fn only_lm_studio_gets_a_first_line_of_its_own_when_the_prompt_changes() {
        let reply = |extra: Value| {
            let mut v = json!({"choices": [{"message": {"content": "{}"}}]});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        let prompts = |seen: &Captured| -> Vec<String> {
            let seen = seen.lock().unwrap();
            seen.iter().map(|(_, b)| b["messages"][0]["content"].as_str().unwrap().to_string()).collect()
        };
        for lm_studio in [false, true] {
            let (base, seen) = serve(200, reply(if lm_studio { json!({"stats": {}}) } else { json!({}) })).await;
            let backend = OpenAiBackend::new(&settings(base)).unwrap();
            for system in ["a", "a", "a", "b", "a"] {
                let messages = vec![ChatMessage::system(system), ChatMessage::user("usr")];
                backend.complete(&ModelRequest { messages, ..request() }).await.unwrap();
            }
            let p = prompts(&seen);
            assert_eq!(p[0], "a", "the first answer tells who serves");
            if !lm_studio {
                assert_eq!(p, ["a", "a", "a", "b", "a"]);
                continue;
            }
            assert!(p[1].ends_with("]\na") && p[1] == p[2], "the same prompt keeps its cache: {p:?}");
            assert!(p[3].ends_with("]\nb") && p[4].ends_with("]\na") && p[4] != p[1], "{p:?}");
        }
    }

    #[tokio::test]
    async fn sends_the_api_key_as_bearer_when_set() {
        let (base, seen) = serve(200, json!({"choices": [{"message": {"content": "{}"}}]})).await;
        let s = LlmSettings { api_key: Some("sk-local".into()), ..settings(base) };
        OpenAiBackend::new(&s).unwrap().complete(&request()).await.unwrap();
        assert_eq!(seen.lock().unwrap()[0].0.as_deref(), Some("Bearer sk-local"));
    }

    #[tokio::test]
    async fn http_error_carries_status_and_truncated_body() {
        let (base, _) = serve(404, json!({"error": "model 'x' not found"})).await;
        let err = OpenAiBackend::new(&settings(base)).unwrap().complete(&request()).await;
        match err {
            Err(LlmError::Status { status: 404, body }) => assert!(body.contains("not found")),
            other => panic!("attendu Status 404, obtenu {other:?}"),
        }
    }

    #[tokio::test]
    async fn empty_choices_is_a_bad_response() {
        let (base, _) = serve(200, json!({"choices": []})).await;
        let err = OpenAiBackend::new(&settings(base)).unwrap().complete(&request()).await;
        assert!(matches!(err, Err(LlmError::BadResponse(_))), "{err:?}");
    }

    #[tokio::test]
    async fn unreachable_backend_is_an_error_not_a_hang() {
        // Port fermé : l'erreur de connexion remonte, sans mentionner l'URL.
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        drop(l);
        let err = OpenAiBackend::new(&settings(base)).unwrap().complete(&request()).await;
        match err {
            Err(LlmError::Http(msg)) => assert!(!msg.contains("127.0.0.1"), "{msg}"),
            other => panic!("attendu Http, obtenu {other:?}"),
        }
    }

    /// Serveur lent qui note combien de requêtes sont en vol en même temps.
    async fn slow_server(peak: Arc<std::sync::atomic::AtomicUsize>) -> String {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let live = Arc::new(AtomicUsize::new(0));
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(_): Json<Value>| {
                let (live, peak) = (live.clone(), peak.clone());
                async move {
                    let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                    live.fetch_sub(1, Ordering::SeqCst);
                    Json(json!({"choices": [{"message": {"content": "{}"}}]}))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn calls_are_queued_instead_of_overlapping_the_model_server() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for (limit, expected_peak) in [(1usize, 1usize), (2, 2)] {
            let peak = Arc::new(AtomicUsize::new(0));
            let base = slow_server(peak.clone()).await;
            let s = LlmSettings { max_concurrency: limit, ..settings(base) };
            let backend = Arc::new(OpenAiBackend::new(&s).unwrap());
            let calls: Vec<_> = (0..4)
                .map(|_| {
                    let b = backend.clone();
                    tokio::spawn(async move { b.complete(&request()).await })
                })
                .collect();
            for c in calls {
                c.await.unwrap().unwrap();
            }
            assert_eq!(peak.load(Ordering::SeqCst), expected_peak, "limite {limit}");
        }
    }
}
