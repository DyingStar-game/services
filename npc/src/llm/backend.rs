//! Backend modèle : une interface, une implémentation compatible OpenAI
//! (`POST {base}/chat/completions`) qui couvre Ollama et LM Studio.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};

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
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// `reasoning_effort` de l'API (`none`, `low`…) ; `None` = paramètre omis.
    pub reasoning_effort: Option<String>,
    /// Schéma JSON imposé à la sortie (décodage contraint).
    pub schema: Value,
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

/// Client HTTP d'un serveur compatible OpenAI.
pub struct OpenAiBackend {
    client: Client,
    url: String,
    api_key: Option<String>,
}

impl OpenAiBackend {
    pub fn new(settings: &LlmSettings) -> Result<Self, LlmError> {
        if settings.base_url.trim().is_empty() {
            return Err(LlmError::Config("LLM_BASE_URL est vide".into()));
        }
        let client = Client::builder()
            .timeout(settings.timeout)
            .build()
            .map_err(|e| LlmError::Config(format!("client HTTP : {e}")))?;
        Ok(Self {
            client,
            url: format!("{}/chat/completions", settings.base_url.trim_end_matches('/')),
            api_key: settings.api_key.clone(),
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

#[derive(Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<Usage>,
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
        let started = Instant::now();
        let mut http = self.client.post(&self.url).json(&Self::body(req));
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
            return Err(LlmError::Status {
                status: status.as_u16(),
                body: body.chars().take(300).collect(),
            });
        }
        let parsed: ChatResponse = resp
            .json()
            .await
            .map_err(|e| LlmError::BadResponse(e.without_url().to_string()))?;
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
    /// garde les requêtes reçues.
    pub struct FakeBackend {
        script: Mutex<VecDeque<Result<String, LlmError>>>,
        pub seen: Mutex<Vec<ModelRequest>>,
        pub delay: Duration,
    }

    impl FakeBackend {
        pub fn new(script: Vec<Result<String, LlmError>>) -> Self {
            Self { script: Mutex::new(script.into()), seen: Mutex::default(), delay: Duration::ZERO }
        }
        pub fn replying(texts: &[&str]) -> Self {
            Self::new(texts.iter().map(|t| Ok(t.to_string())).collect())
        }
        pub fn calls(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl ModelBackend for FakeBackend {
        async fn complete(&self, req: &ModelRequest) -> Result<ModelOutput, LlmError> {
            self.seen.lock().unwrap().push(req.clone());
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            self.script
                .lock()
                .unwrap()
                .pop_front()
                .expect("FakeBackend : script épuisé")
                .map(|content| ModelOutput {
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

    use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
    use tokio::net::TcpListener;

    use super::*;

    type Captured = Arc<Mutex<Vec<(Option<String>, Value)>>>;

    /// Serveur OpenAI factice sur un port libre ; renvoie `(status, body)` fixes.
    async fn serve(status: u16, body: Value) -> (String, Captured) {
        let captured: Captured = Arc::default();
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                post(
                    move |State(c): State<Captured>,
                          headers: axum::http::HeaderMap,
                          Json(req): Json<Value>| {
                        let body = body.clone();
                        async move {
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string);
                            c.lock().unwrap().push((auth, req));
                            (StatusCode::from_u16(status).unwrap(), Json(body))
                        }
                    },
                ),
            )
            .with_state(captured.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, captured)
    }

    fn request() -> ModelRequest {
        ModelRequest {
            model: "qwen2.5:3b".into(),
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
    async fn sends_the_api_key_as_bearer_when_set() {
        let (base, seen) =
            serve(200, json!({"choices": [{"message": {"content": "{}"}}]})).await;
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
}
