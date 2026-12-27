//! The heads of the power's companies, kept as their CEO in `social`. The world's file founds the companies with nobody
//! at their head; the citizen who heads one (`client::citizen::Head`) becomes an NPC once a player speaks to them
//! (`client::settlers`), and takes the office for as long as they are one. Never a player's: social refuses.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use reqwest::Method;
use serde_json::json;
use tracing::{info, warn};
use uuid::Uuid;

use super::service_http::ServiceHttp;

/// Pause before a failed call about one company is tried again.
const RETRY: Duration = Duration::from_secs(300);

pub struct CompanyHeads {
    social: ServiceHttp,
    /// Company -> the NPC put at its head.
    in_office: HashMap<Uuid, Uuid>,
    /// Those to take the office back from.
    leaving: Vec<(Uuid, Uuid)>,
    retry_at: HashMap<Uuid, Instant>,
}

/// Pure: who leaves the office (another heads the company, or nobody) and who takes it.
fn moves(in_office: &HashMap<Uuid, Uuid>, heads: &HashMap<Uuid, Uuid>) -> (Vec<(Uuid, Uuid)>, Vec<(Uuid, Uuid)>) {
    let not_in = |a: &HashMap<Uuid, Uuid>, b: &HashMap<Uuid, Uuid>| {
        a.iter().filter(|(c, n)| b.get(c) != Some(n)).map(|(c, n)| (*c, *n)).collect()
    };
    (not_in(in_office, heads), not_in(heads, in_office))
}

impl CompanyHeads {
    pub fn new(social: ServiceHttp) -> Self {
        Self { social, in_office: HashMap::new(), leaving: Vec::new(), retry_at: HashMap::new() }
    }

    /// `heads`: company -> NPC, as it is now; `gone`: those let go since the last round.
    pub async fn reconcile(&mut self, heads: &HashMap<Uuid, Uuid>, gone: Vec<(Uuid, Uuid)>) {
        let (out, _) = moves(&self.in_office, heads);
        for (company, npc) in out.into_iter().chain(gone) {
            self.in_office.remove(&company);
            if !self.leaving.contains(&(company, npc)) {
                self.leaving.push((company, npc));
            }
        }
        let now = Instant::now();
        for (company, npc) in std::mem::take(&mut self.leaving) {
            // 409: not the CEO any more; 404: the company is gone.
            if self.waiting(company, now) || !self.call("revoke-ceo", company, npc, &[404, 409], now).await {
                self.leaving.push((company, npc));
            } else {
                info!(%company, %npc, "no longer at the head of the company");
            }
        }
        for (company, npc) in moves(&self.in_office, heads).1 {
            if !self.waiting(company, now) && self.call("appoint-ceo", company, npc, &[], now).await {
                info!(%company, %npc, "at the head of the company");
                self.in_office.insert(company, npc);
            }
        }
    }

    fn waiting(&self, company: Uuid, now: Instant) -> bool {
        self.retry_at.get(&company).is_some_and(|t| *t > now)
    }

    async fn call(&mut self, what: &str, company: Uuid, npc: Uuid, also_ok: &[u16], now: Instant) -> bool {
        let path = format!("/api/internal/corporations/{company}/{what}");
        match self.social.send(Method::POST, &path, Some(&json!({ "playerId": npc })), also_ok).await {
            Ok(_) => {
                self.retry_at.remove(&company);
                true
            }
            Err(e) => {
                warn!(%company, %npc, what, error = %e, "head of a company; tried again later");
                self.retry_at.insert(company, now + RETRY);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_company_changes_hands_once() {
        let id = Uuid::from_u128;
        let before = HashMap::from([(id(1), id(11)), (id(2), id(12))]);
        let now = HashMap::from([(id(1), id(11)), (id(2), id(22)), (id(3), id(13))]);
        let (out, mut into) = moves(&before, &now);
        into.sort();
        assert_eq!((out, into), (vec![(id(2), id(12))], vec![(id(2), id(22)), (id(3), id(13))]));
        assert_eq!(moves(&now, &now), (vec![], vec![]));
    }
}
