//! The heads of the power's companies, kept as their CEO in `social`. The world's file founds the companies with nobody
//! at their head; the citizen who heads one (`client::citizen::Head`) becomes an NPC once a player speaks to them
//! (`client::settlers`), and takes the office for as long as they are one. Never a player's: social refuses. The offices
//! of the villages held by citizens (« Second », « Greffier ») go the same way ([`Post`]).

use std::{
    collections::HashMap,
    fmt::Debug,
    hash::Hash,
    time::{Duration, Instant},
};

use reqwest::Method;
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use super::{service_http::ServiceHttp, settlers::Office};

/// Pause before a failed call about one post is tried again: a citizen just settled has no profile in social yet.
const RETRY: Duration = Duration::from_secs(30);

/// Something an NPC may hold in `social`: how it is given and taken back. The statuses beside a call are those that
/// say there is nothing left to do.
pub trait Post: Clone + Eq + Hash + Debug {
    fn give(&self, npc: Uuid) -> Call;
    fn take_back(&self, npc: Uuid) -> Call;
}

pub struct Call {
    method: Method,
    path: String,
    body: Option<Value>,
    also_ok: &'static [u16],
}

/// The head of a company.
impl Post for Uuid {
    fn give(&self, npc: Uuid) -> Call {
        let path = format!("/api/internal/corporations/{self}/appoint-ceo");
        Call { method: Method::POST, path, body: Some(json!({ "playerId": npc })), also_ok: &[] }
    }

    /// 409: not the CEO any more; 404: the company is gone.
    fn take_back(&self, npc: Uuid) -> Call {
        let path = format!("/api/internal/corporations/{self}/revoke-ceo");
        Call { method: Method::POST, path, body: Some(json!({ "playerId": npc })), also_ok: &[404, 409] }
    }
}

/// An office of a village.
impl Post for Office {
    /// 409: a member already, from a round before this client restarted.
    fn give(&self, npc: Uuid) -> Call {
        let path = format!("/api/internal/players/{npc}/politics");
        Call { method: Method::PUT, path, body: Some(json!({ "entityId": self.0, "office": self.1 })), also_ok: &[409] }
    }

    /// 403: no member any more.
    fn take_back(&self, npc: Uuid) -> Call {
        let path = format!("/api/internal/players/{npc}/politics?entityId={}", self.0);
        Call { method: Method::DELETE, path, body: None, also_ok: &[403, 404] }
    }
}

pub struct Holders<P> {
    social: ServiceHttp,
    /// Post -> the NPC who has it.
    in_office: HashMap<P, Uuid>,
    /// Those to take the post back from.
    leaving: Vec<(P, Uuid)>,
    retry_at: HashMap<P, Instant>,
}

/// Posts and the NPC of each.
type Named<P> = Vec<(P, Uuid)>;

/// Pure: who leaves the post (another has it, or nobody) and who takes it.
fn moves<P: Post>(in_office: &HashMap<P, Uuid>, holders: &HashMap<P, Uuid>) -> (Named<P>, Named<P>) {
    let not_in = |a: &HashMap<P, Uuid>, b: &HashMap<P, Uuid>| {
        a.iter().filter(|(p, n)| b.get(p) != Some(n)).map(|(p, n)| (p.clone(), *n)).collect()
    };
    (not_in(in_office, holders), not_in(holders, in_office))
}

impl<P: Post> Holders<P> {
    pub fn new(social: ServiceHttp) -> Self {
        Self { social, in_office: HashMap::new(), leaving: Vec::new(), retry_at: HashMap::new() }
    }

    /// `holders`: post -> NPC, as it is now; `gone`: those let go since the last round.
    pub async fn reconcile(&mut self, holders: &HashMap<P, Uuid>, gone: Vec<(P, Uuid)>) {
        let (out, _) = moves(&self.in_office, holders);
        for (post, npc) in out.into_iter().chain(gone) {
            self.in_office.remove(&post);
            if !self.leaving.contains(&(post.clone(), npc)) {
                self.leaving.push((post, npc));
            }
        }
        let now = Instant::now();
        for (post, npc) in std::mem::take(&mut self.leaving) {
            if self.waiting(&post, now) || !self.call(&post, npc, post.take_back(npc), now).await {
                self.leaving.push((post, npc));
            } else {
                info!(?post, %npc, "no longer in office");
            }
        }
        for (post, npc) in moves(&self.in_office, holders).1 {
            if !self.waiting(&post, now) && self.call(&post, npc, post.give(npc), now).await {
                info!(?post, %npc, "in office");
                self.in_office.insert(post, npc);
            }
        }
    }

    fn waiting(&self, post: &P, now: Instant) -> bool {
        self.retry_at.get(post).is_some_and(|t| *t > now)
    }

    async fn call(&mut self, post: &P, npc: Uuid, c: Call, now: Instant) -> bool {
        match self.social.send(c.method, &c.path, c.body.as_ref(), c.also_ok).await {
            Ok(_) => {
                self.retry_at.remove(post);
                true
            }
            Err(e) => {
                warn!(?post, %npc, path = c.path, error = %e, "a post in social; tried again later");
                self.retry_at.insert(post.clone(), now + RETRY);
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

    #[test]
    fn an_office_of_a_village_is_given_by_its_title() {
        let (site, npc) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let c = (site, "Greffier".to_string()).give(npc);
        assert_eq!((c.method, c.path), (Method::PUT, format!("/api/internal/players/{npc}/politics")));
        assert_eq!(c.body, Some(json!({ "entityId": site, "office": "Greffier" })));
    }
}
