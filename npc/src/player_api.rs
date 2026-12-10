//! Les API **joueur** de Social et d'Économie, appelées par le PNJ au travers de la
//! gateway (`gateway::services`), avec son propre compte.
//!
//! Un PNJ est un utilisateur Keycloak comme un autre : il appelle exactement les routes
//! qu'un joueur appelle (`/api/me`, `/api/me/wallet`, `/api/transfers`…), jamais les
//! routes `/api/internal`. Il n'a donc aucun passe-droit : mêmes règles, mêmes taxes,
//! mêmes sanctions que pour un joueur.
//!
//! Les résultats sont rendus en **faits** courts (`describe_*`) que le harnais fait
//! formuler par le modèle ; le JSON des services n'atteint jamais le prompt.

use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::gateway::{services::ServiceCall, skill::Desk};

/// Combien de réponses d'erreur on garde dans un message (corps tronqué).
const BODY_CHARS: usize = 200;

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
    active_sanctions: Vec<Value>,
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

fn call(service: &str, method: &str, path: &str, query: &[(&str, &str)], body: Option<Value>) -> ServiceCall {
    ServiceCall {
        service: service.into(),
        method: method.into(),
        path: path.into(),
        query: query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body,
    }
}

fn cut(v: &Value) -> String {
    v.to_string().chars().take(BODY_CHARS).collect()
}

async fn get<T: for<'de> Deserialize<'de>>(
    desk: &Desk,
    service: &str,
    path: &str,
    query: &[(&str, &str)],
) -> Result<T, String> {
    match desk.ask(call(service, "GET", path, query, None)).await? {
        (200, body) => serde_json::from_value(body).map_err(|e| format!("{service} {path} : {e}")),
        (status, body) => Err(format!("{service} {path} : {status} {}", cut(&body))),
    }
}

/// Profil social du PNJ : corporations, groupe, politique, réputation.
/// (La réputation est facultative : son absence ne fait pas échouer le reste.)
pub async fn social_status(desk: &Desk) -> Result<SocialStatus, String> {
    let me: MeBody = get(desk, "social", "/api/me", &[]).await?;
    let rep: Option<ReputationBody> = get(desk, "social", "/api/me/reputation", &[("limit", "1")]).await.ok();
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
pub async fn wallet(desk: &Desk) -> Result<Wallet, String> {
    let w: WalletBody = get(desk, "economie", "/api/me/wallet", &[]).await?;
    Ok(Wallet { balances: w.accounts.into_iter().map(|a| (a.currency, a.balance)).collect() })
}

/// Virement de crédits à un joueur. Le montant est celui que reçoit le destinataire ;
/// la taxe éventuelle est à la charge du PNJ (règle d'Économie, inchangée).
pub async fn transfer(desk: &Desk, to: Uuid, amount: u64, memo: &str) -> Result<Transfer, String> {
    let body = json!({ "toPlayerId": to, "amount": amount, "memo": memo });
    let (status, body) = desk.ask(call("economie", "POST", "/api/transfers", &[], Some(body))).await?;
    if (200..300).contains(&status) {
        return Ok(Transfer::Done);
    }
    let text = body.to_string();
    Ok(match status {
        409 if text.contains("INSUFFICIENT_FUNDS") => Transfer::Insufficient,
        404 => Transfer::UnknownRecipient,
        400 | 403 | 409 => Transfer::Refused,
        _ => return Err(format!("economie : {status} {}", cut(&body))),
    })
}

/// Montant lisible. Les montants sont des unités mineures entières : on les donne tels
/// quels, sans inventer de conversion que le jeu ne définit pas.
fn amount(n: i64, currency: &str) -> String {
    if currency == "credits" {
        format!("{n} crédits")
    } else {
        format!("{n} {currency}")
    }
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
        Transfer::Insufficient => {
            format!("tu n'as pas assez d'argent pour donner {} à {to}", amount(paid as i64, "credits"))
        }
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

    /// Par le relais : les mêmes routes qu'un joueur, les réponses lues en faits, les refus
    /// d'Économie rendus comme des issues, pas comme des pannes.
    #[tokio::test]
    async fn through_the_gateway_as_a_player() {
        let (desk, _calls, mut asks) = Desk::with_services();
        tokio::spawn(async move {
            while let Some(a) = asks.recv().await {
                let c = &a.call;
                let answer = match (c.service.as_str(), c.method.as_str(), c.path.as_str()) {
                    ("social", "GET", "/api/me") => {
                        (200, json!({ "corporations": [{ "name": "Mineurs Unis", "ticker": "MU" }] }))
                    }
                    ("social", "GET", "/api/me/reputation") => {
                        assert_eq!(c.query.get("limit").map(String::as_str), Some("1"));
                        (200, json!({ "reputation": 4, "activeSanctions": [] }))
                    }
                    ("economie", "GET", "/api/me/wallet") => {
                        (200, json!({ "accounts": [{ "currency": "credits", "balance": 12 }] }))
                    }
                    ("economie", "POST", "/api/transfers") => (409, json!({ "error": "INSUFFICIENT_FUNDS" })),
                    other => panic!("unexpected {other:?}"),
                };
                let _ = a.done.send(Ok(answer));
            }
        });
        let social = social_status(&desk).await.unwrap();
        assert_eq!(social.corporations, ["Mineurs Unis [MU]"]);
        assert_eq!(social.reputation, Some(4));
        assert_eq!(describe_wallet(&wallet(&desk).await.unwrap()), "tu as 12 crédits sur ton compte");
        assert_eq!(transfer(&desk, Uuid::new_v4(), 50, "don").await.unwrap(), Transfer::Insufficient);
    }
}
