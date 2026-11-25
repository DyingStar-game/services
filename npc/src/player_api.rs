//! Les API **joueur** de Social et d'Économie, appelées avec le token du PNJ.
//!
//! Un PNJ est un utilisateur Keycloak comme un autre (voir `keycloak::tokens`) : ce
//! module lui fait appeler exactement les routes qu'un joueur appelle (`/api/me`,
//! `/api/me/wallet`, `/api/transfers`…), jamais les routes `/api/internal`. Il n'a donc
//! aucun passe-droit : mêmes règles, mêmes taxes, mêmes sanctions que pour un joueur.
//!
//! Les résultats sont rendus en **faits** courts (`describe_*`) que le harnais fait
//! formuler par le modèle ; le JSON des services n'atteint jamais le prompt.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    error::{NpcError, Result},
    keycloak::TokenManager,
};

/// Combien de réponses d'erreur on garde dans un message (corps tronqué).
const BODY_CHARS: usize = 200;

pub struct PlayerApi {
    http: reqwest::Client,
    social: String,
    economie: String,
    tokens: Arc<TokenManager>,
}

/// Ce que Social sait du PNJ, réduit à ce qu'il peut dire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SocialStatus {
    /// `Nom [TICKER]`.
    pub corporations: Vec<String>,
    pub group: Option<String>,
    /// Entités politiques (commune, pays…) : `Nom`.
    pub politics: Vec<String>,
    pub reputation: Option<i64>,
    pub active_sanctions: usize,
}

/// Solde par devise.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wallet {
    pub balances: Vec<(String, i64)>,
}

/// Issue d'un virement : les refus attendus sont des résultats, pas des erreurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transfer {
    Done,
    /// `INSUFFICIENT_FUNDS`.
    Insufficient,
    /// Le destinataire n'a pas de compte ou n'existe pas pour Économie.
    UnknownRecipient,
    /// Refusé par les règles (sanction, compte gelé…).
    Refused,
}

#[derive(Deserialize)]
struct MeBody {
    #[serde(default)]
    corporations: Vec<NameRef>,
    #[serde(default)]
    politics: Vec<NameRef>,
    #[serde(default)]
    group: Option<GroupBody>,
}

#[derive(Deserialize)]
struct NameRef {
    name: String,
    #[serde(default)]
    ticker: Option<String>,
}

#[derive(Deserialize)]
struct GroupBody {
    name: String,
}

#[derive(Deserialize)]
struct ReputationBody {
    reputation: i64,
    #[serde(rename = "activeSanctions", default)]
    active_sanctions: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct WalletBody {
    accounts: Vec<AccountBody>,
}

#[derive(Deserialize)]
struct AccountBody {
    currency: String,
    balance: i64,
}

impl PlayerApi {
    /// `None` tant que ni `SOCIAL_URL` ni `ECONOMIE_URL` ne sont renseignées.
    pub fn new(http: reqwest::Client, social: &str, economie: &str, tokens: Arc<TokenManager>) -> Option<Self> {
        if social.is_empty() && economie.is_empty() {
            return None;
        }
        Some(Self { http, social: social.to_string(), economie: economie.to_string(), tokens })
    }

    pub fn has_social(&self) -> bool {
        !self.social.is_empty()
    }

    pub fn has_economie(&self) -> bool {
        !self.economie.is_empty()
    }

    async fn bearer(&self, id: Uuid, login: &str) -> Result<String> {
        self.tokens.token_for(id, login).await
    }

    async fn get<T: for<'de> Deserialize<'de>>(
        &self,
        service: &'static str,
        base: &str,
        id: Uuid,
        login: &str,
        path: &str,
    ) -> Result<T> {
        let res = self
            .http
            .get(format!("{base}{path}"))
            .bearer_auth(self.bearer(id, login).await?)
            .send()
            .await
            .map_err(|e| NpcError::upstream(service, 0, e.to_string()))?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            let body = res.text().await.unwrap_or_default();
            return Err(NpcError::upstream(service, status, body.chars().take(BODY_CHARS).collect::<String>()));
        }
        res.json().await.map_err(|e| NpcError::upstream(service, 0, e.to_string()))
    }

    /// Profil social du PNJ : corporations, groupe, politique, réputation.
    /// (La réputation est facultative : son absence ne fait pas échouer le reste.)
    pub async fn social_status(&self, id: Uuid, login: &str) -> Result<SocialStatus> {
        let me: MeBody = self.get("social", &self.social, id, login, "/api/me").await?;
        let rep: Option<ReputationBody> =
            self.get("social", &self.social, id, login, "/api/me/reputation?limit=1").await.ok();
        Ok(SocialStatus {
            corporations: me
                .corporations
                .into_iter()
                .map(|c| match c.ticker {
                    Some(t) if !t.is_empty() => format!("{} [{t}]", c.name),
                    _ => c.name,
                })
                .collect(),
            group: me.group.map(|g| g.name),
            politics: me.politics.into_iter().map(|p| p.name).collect(),
            reputation: rep.as_ref().map(|r| r.reputation),
            active_sanctions: rep.map_or(0, |r| r.active_sanctions.len()),
        })
    }

    /// Soldes du PNJ (le compte `credits` est créé au premier appel, comme pour un joueur).
    pub async fn wallet(&self, id: Uuid, login: &str) -> Result<Wallet> {
        let w: WalletBody = self.get("economie", &self.economie, id, login, "/api/me/wallet").await?;
        Ok(Wallet { balances: w.accounts.into_iter().map(|a| (a.currency, a.balance)).collect() })
    }

    /// Virement de crédits à un joueur. Le montant est celui que reçoit le destinataire ;
    /// la taxe éventuelle est à la charge du PNJ (règle d'Économie, inchangée).
    pub async fn transfer(&self, id: Uuid, login: &str, to: Uuid, amount: u64, memo: &str) -> Result<Transfer> {
        let res = self
            .http
            .post(format!("{}/api/transfers", self.economie))
            .bearer_auth(self.bearer(id, login).await?)
            .json(&json!({ "toPlayerId": to, "amount": amount, "memo": memo }))
            .send()
            .await
            .map_err(|e| NpcError::upstream("economie", 0, e.to_string()))?;
        let status = res.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(Transfer::Done);
        }
        let body = res.text().await.unwrap_or_default();
        Ok(match status {
            409 if body.contains("INSUFFICIENT_FUNDS") => Transfer::Insufficient,
            404 => Transfer::UnknownRecipient,
            400 | 403 | 409 => Transfer::Refused,
            _ => {
                return Err(NpcError::upstream("economie", status, body.chars().take(BODY_CHARS).collect::<String>()));
            }
        })
    }
}

/// Montant lisible. Les montants sont des unités mineures entières : on les donne tels
/// quels, sans inventer de conversion que le jeu ne définit pas.
fn amount(n: i64, currency: &str) -> String {
    if currency == "credits" { format!("{n} crédits") } else { format!("{n} {currency}") }
}

/// Fait à faire dire par le modèle : ce que Social sait du PNJ.
pub fn describe_social(s: &SocialStatus) -> String {
    let mut parts = Vec::new();
    parts.push(match s.corporations.as_slice() {
        [] => "tu n'appartiens à aucune corporation".to_string(),
        c => format!("tu fais partie de : {}", c.join(", ")),
    });
    if let Some(g) = &s.group {
        parts.push(format!("tu es dans le groupe « {g} »"));
    }
    if !s.politics.is_empty() {
        parts.push(format!("tu relèves de : {}", s.politics.join(", ")));
    }
    if let Some(r) = s.reputation {
        parts.push(format!("ta réputation est de {r}"));
    }
    if s.active_sanctions > 0 {
        parts.push(format!("tu as {} sanction(s) en cours", s.active_sanctions));
    }
    parts.join(" ; ")
}

/// Fait à faire dire par le modèle : le solde du PNJ.
pub fn describe_wallet(w: &Wallet) -> String {
    if w.balances.is_empty() {
        return "tu n'as aucun argent".into();
    }
    let list: Vec<String> = w.balances.iter().map(|(c, n)| amount(*n, c)).collect();
    format!("tu as {} sur ton compte", list.join(" et "))
}

/// Fait à faire dire par le modèle : l'issue d'un virement vers `to` (nom affiché).
pub fn describe_transfer(outcome: &Transfer, to: &str, paid: u64) -> String {
    match outcome {
        Transfer::Done => format!("tu viens de donner {} à {to}", amount(paid as i64, "credits")),
        Transfer::Insufficient => format!("tu n'as pas assez d'argent pour donner {} à {to}", amount(paid as i64, "credits")),
        Transfer::UnknownRecipient => format!("tu ne peux pas envoyer d'argent à {to} : son compte est introuvable"),
        Transfer::Refused => format!("le virement vers {to} a été refusé par les règles du jeu"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn social_fact_lists_what_is_known_and_nothing_else() {
        let s = SocialStatus {
            corporations: vec!["Mineurs Unis [MU]".into()],
            group: Some("Convoi".into()),
            politics: vec![],
            reputation: Some(12),
            active_sanctions: 0,
        };
        let f = describe_social(&s);
        assert!(f.contains("Mineurs Unis [MU]") && f.contains("Convoi") && f.contains("12"));
        assert!(!f.contains("sanction"), "pas de sanction : rien à dire : {f}");
        assert!(describe_social(&SocialStatus::default()).contains("aucune corporation"));
    }

    #[test]
    fn wallet_fact_uses_the_amounts_as_the_service_gives_them() {
        let w = Wallet { balances: vec![("credits".into(), 1500)] };
        assert_eq!(describe_wallet(&w), "tu as 1500 crédits sur ton compte");
        assert_eq!(describe_wallet(&Wallet::default()), "tu n'as aucun argent");
    }

    #[test]
    fn every_transfer_outcome_is_phrased() {
        for o in [Transfer::Done, Transfer::Insufficient, Transfer::UnknownRecipient, Transfer::Refused] {
            assert!(describe_transfer(&o, "Alice", 50).contains("Alice"));
        }
    }

    /// Appels réels avec le token d'un vrai PNJ contre Social et Économie : ignoré par défaut.
    /// Prend le premier PNJ de la base `DATABASE_URL` ; mêmes variables que le service.
    ///
    /// ```text
    /// set -a; . ./.env; set +a; cargo test live_player_api -- --ignored --nocapture
    /// ```
    #[tokio::test]
    #[ignore = "nécessite Keycloak, Social, Économie et une base avec un PNJ"]
    async fn live_player_api() {
        use crate::{config::Config, crypto::PasswordBox, events::EventSink, keycloak::{KcAdmin, ServiceToken}};
        let cfg = Config::from_env();
        let http = reqwest::Client::new();
        let pool = crate::db::connection::init(&cfg.database_url).await.unwrap();
        let (id, login): (Uuid, String) =
            sqlx::query_as("SELECT id, login FROM npcs ORDER BY created_at LIMIT 1").fetch_one(&pool).await.unwrap();
        let svc = Arc::new(ServiceToken::new(
            http.clone(), cfg.token_url(), cfg.service_client_id.clone(), cfg.service_client_secret.clone(),
        ));
        let kc = Arc::new(KcAdmin::new(http.clone(), &cfg.keycloak_url, &cfg.keycloak_realm, svc));
        let tokens = Arc::new(TokenManager::new(
            http.clone(), cfg.token_url(), cfg.npc_login_client_id.clone(), cfg.npc_login_client_secret.clone(),
            pool.clone(), PasswordBox::from_base64(&cfg.npc_password_key).unwrap(), kc, EventSink::spawn(pool),
        ));
        let api = PlayerApi::new(http, &cfg.social_url, &cfg.economie_url, tokens).expect("SOCIAL_URL / ECONOMIE_URL");

        let social = api.social_status(id, &login).await.expect("social /api/me avec le token du PNJ");
        println!("social  : {social:?}\n  → {}", describe_social(&social));
        let wallet = api.wallet(id, &login).await.expect("economie /api/me/wallet avec le token du PNJ");
        println!("wallet  : {wallet:?}\n  → {}", describe_wallet(&wallet));
        // Un PNJ sans argent : le refus attendu est « fonds insuffisants », pas une erreur.
        let to: Uuid = "24ed18cd-2ff9-4684-a4f8-5fa0762456df".parse().unwrap();
        let t = api.transfer(id, &login, to, 5, "test live").await.expect("economie /api/transfers");
        println!("virement: {t:?}\n  → {}", describe_transfer(&t, "devplayer", 5));
    }
}
