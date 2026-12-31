//! One service called with the client's service account: the base URL, the bearer, and how an
//! answer is turned into a result. Shared by everything the cluster client asks of the game's
//! services directly (universesimulator, social), so each call is one line.

use std::sync::Arc;

use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    error::{NpcError, Result},
    keycloak::service_token::ServiceToken,
};

#[derive(Clone)]
pub struct ServiceHttp {
    http: reqwest::Client,
    token: Arc<ServiceToken>,
    service: &'static str,
    base: String,
}

impl ServiceHttp {
    pub fn new(http: reqwest::Client, token: Arc<ServiceToken>, service: &'static str, base: &str) -> Self {
        Self { http, token, service, base: base.trim_end_matches('/').to_string() }
    }

    /// Sends a call; an answer outside 2xx and `also_ok` is an error naming the service and the route.
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        also_ok: &[u16],
    ) -> Result<reqwest::Response> {
        let mut req =
            self.http.request(method.clone(), format!("{}{path}", self.base)).bearer_auth(self.token.bearer().await?);
        if let Some(b) = body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|e| NpcError::upstream(self.service, 0, e.to_string()))?;
        let status = res.status().as_u16();
        if res.status().is_success() || also_ok.contains(&status) {
            Ok(res)
        } else {
            Err(NpcError::upstream(self.service, status, format!("{method} {path} refused")))
        }
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let res = self.send(Method::GET, path, None, &[]).await?;
        res.json().await.map_err(|e| NpcError::upstream(self.service, 0, e.to_string()))
    }
}
