//! HTTP implementations of the service clients.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::http::{optional, Upstream};
use super::token::TokenProvider;
use super::*;
use crate::config::Config;
use crate::error::Result;

pub fn build(cfg: &Config) -> Clients {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_millis(cfg.http_timeout_ms))
        .build()
        .expect("reqwest client");
    let token = Arc::new(TokenProvider::new(
        http.clone(),
        cfg.oidc_token_url.clone(),
        cfg.service_client_id.clone(),
        cfg.service_client_secret.clone(),
        cfg.outbound_internal_key.clone(),
    ));
    let api = |name, url: &str| Upstream::new(name, &format!("{}/api/internal", url.trim_end_matches('/')), http.clone(), Some(token.clone()));
    Clients {
        social: Arc::new(HttpSocial(api("social", &cfg.social_api_url))),
        inventory: Arc::new(HttpInventory(api("inventory", &cfg.inventory_api_url))),
        mission: Arc::new(HttpMission(api("mission", &cfg.mission_api_url))),
        economie: Arc::new(HttpEconomie(api("economie", &cfg.economie_api_url))),
        persistence: Arc::new(HttpPersistence(Upstream::new("persistence", &cfg.persistence_api_url, http.clone(), None))),
        law: Arc::new(HttpLaw(api("law", cfg.law_api_url.as_deref().unwrap_or_default()))),
        terrain: Arc::new(terrain::HttpTerrain::new(cfg.terrain_url.as_deref(), &cfg.terrain_channel, http.clone())),
        weather: Arc::new(weather::HttpWeather::new(&cfg.weather_url, http.clone())),
    }
}

pub(super) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
}

// ── Social ───────────────────────────────────────────────────────────────────

struct HttpSocial(Upstream);

#[async_trait]
impl SocialClient for HttpSocial {
    async fn get_entity(&self, id: Uuid) -> Result<Option<PoliticalEntity>> {
        optional(self.0.get(&format!("/politics/{id}")).await)
    }

    async fn find_entity_by_name(&self, name: &str) -> Result<Option<PoliticalEntity>> {
        let page: Page<PoliticalEntity> = self.0.get(&format!("/politics?name={}&limit=1", enc(name))).await?;
        Ok(page.items.into_iter().next())
    }

    async fn create_entity(&self, entity_type: &str, name: &str, description: Option<&str>) -> Result<PoliticalEntity> {
        let mut body = json!({ "type": entity_type, "name": name });
        if let Some(d) = description {
            body["description"] = json!(d);
        }
        self.0.post("/politics", &body).await
    }

    async fn set_parent(&self, id: Uuid, parent_id: Option<Uuid>) -> Result<()> {
        let _: Value = self.0.put(&format!("/politics/{id}/parent"), &json!({ "parentId": parent_id })).await?;
        Ok(())
    }

    async fn adopt_offices(&self, id: Uuid, offices: &[Office]) -> Result<bool> {
        let answer: Option<Value> = optional(self.0.put(&format!("/politics/{id}/offices"), &json!({ "offices": offices })).await)?;
        // No such route in a social from before the offices: the usual titles stay.
        Ok(answer.is_some_and(|a| a["adopted"] == true))
    }

    async fn set_npc_only(&self, id: Uuid, npc_only: bool) -> Result<()> {
        // No such route in a social from before it: left as it was.
        let _: Option<Value> = optional(self.0.put(&format!("/politics/{id}/npc-only"), &json!({ "npcOnly": npc_only })).await)?;
        Ok(())
    }

    async fn ensure_company(&self, company: &WorldCompany) -> Result<Uuid> {
        #[derive(Deserialize)]
        struct Created {
            id: Uuid,
        }
        let created: Created = self.0.put(&format!("/corporations/by-ticker/{}", enc(&company.ticker)), &json!(company)).await?;
        Ok(created.id)
    }

    async fn ancestors(&self, id: Uuid) -> Result<Vec<PoliticalEntity>> {
        self.0.get(&format!("/politics/{id}/ancestors")).await
    }

    async fn notify_player(&self, player: Uuid, notification: &Value) -> Result<()> {
        let _: Value = self.0.post(&format!("/players/{player}/notifications"), notification).await?;
        Ok(())
    }

    async fn add_standing(&self, player: Uuid, domain: &str, amount: i64) -> Result<()> {
        let _: Value = self.0.patch(&format!("/players/{player}/standing"), &json!({ "domain": domain, "amount": amount })).await?;
        Ok(())
    }
}

// ── Inventory ────────────────────────────────────────────────────────────────

struct HttpInventory(Upstream);

/// The most `inventory` reads in one request.
const HOLDERS_AT_ONCE: usize = 1000;

#[derive(Deserialize)]
struct StacksOf {
    stacks: Vec<HeldStack>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeldStack {
    holder_id: Uuid,
    #[serde(flatten)]
    stack: StackView,
}

#[derive(Deserialize)]
struct HoldCreated {
    id: Uuid,
}

#[derive(Deserialize)]
struct PoiCreated {
    id: Uuid,
}

#[async_trait]
impl InventoryClient for HttpInventory {
    async fn warehouse_stacks(&self, warehouses: &[Uuid]) -> Result<Vec<(Uuid, StackView)>> {
        let mut out = Vec::new();
        for ids in warehouses.chunks(HOLDERS_AT_ONCE) {
            let read: StacksOf = self.0.post("/holders/warehouse/stacks", &json!({ "holderIds": ids })).await?;
            out.extend(read.stacks.into_iter().map(|s| (s.holder_id, s.stack)));
        }
        Ok(out)
    }

    async fn stack(&self, h: Holder, good_type: &str) -> Result<Option<StackView>> {
        optional(self.0.get(&format!("/holders/{}/{}/stacks/{}", h.holder_type, h.holder_id, enc(good_type))).await)
    }

    async fn credit(&self, h: Holder, good_type: &str, quantity: i64) -> Result<()> {
        let path = format!("/holders/{}/{}/credit", h.holder_type, h.holder_id);
        let _: Value = self.0.post(&path, &json!({ "goodType": good_type, "quantity": quantity })).await?;
        Ok(())
    }

    async fn debit(&self, h: Holder, good_type: &str, quantity: i64) -> Result<()> {
        let path = format!("/holders/{}/{}/debit", h.holder_type, h.holder_id);
        let _: Value = self.0.post(&path, &json!({ "goodType": good_type, "quantity": quantity })).await?;
        Ok(())
    }

    async fn transfer(&self, from: Holder, to: Holder, good_type: &str, quantity: i64) -> Result<()> {
        let body = json!({ "from": from, "to": to, "goodType": good_type, "quantity": quantity });
        let _: Value = self.0.post("/transfers", &body).await?;
        Ok(())
    }

    async fn create_hold(&self, h: Holder, good_type: &str, quantity: i64, ref_id: &str) -> Result<Uuid> {
        let path = format!("/holders/{}/{}/holds", h.holder_type, h.holder_id);
        let body = json!({ "kind": "stack", "goodType": good_type, "quantity": quantity, "refType": "supply_order", "refId": ref_id });
        let hold: HoldCreated = self.0.post(&path, &body).await?;
        Ok(hold.id)
    }

    async fn consume_hold(&self, hold_id: Uuid, to: Holder) -> Result<()> {
        let _: Value = self.0.post(&format!("/holds/{hold_id}/consume"), &json!({ "to": to })).await?;
        Ok(())
    }

    async fn release_hold(&self, hold_id: Uuid) -> Result<()> {
        let _: Value = self.0.post(&format!("/holds/{hold_id}/release"), &json!({})).await?;
        Ok(())
    }

    async fn create_poi(&self, poi: &NewPoi) -> Result<Uuid> {
        let body = json!({
            "owner": { "type": poi.owner_type, "id": poi.owner_id },
            "name": poi.name,
            "scene": poi.scene,
            "metadata": { "persistence": poi.persistence_id },
            "x": poi.x,
            "y": poi.y,
            "z": poi.z,
            "radiusM": poi.radius_m,
            "visibility": if poi.public { "public" } else { "private" },
        });
        let created: PoiCreated = self.0.post("/pois", &body).await?;
        Ok(created.id)
    }

    async fn move_poi(&self, id: Uuid, [x, y, z]: [f64; 3], radius_m: f64) -> Result<()> {
        let _: Value = self.0.patch(&format!("/pois/{id}"), &json!({ "x": x, "y": y, "z": z, "radiusM": radius_m })).await?;
        Ok(())
    }

    async fn find_poi_by_persistence(&self, persistence_id: Uuid) -> Result<Option<Uuid>> {
        match self.0.get::<PoiCreated>(&format!("/pois/by-persistence/{persistence_id}")).await {
            Ok(poi) => Ok(Some(poi.id)),
            Err(e) if e.upstream_status() == Some(404) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

// ── Mission ──────────────────────────────────────────────────────────────────

struct HttpMission(Upstream);

#[derive(Deserialize)]
struct MissionCreated {
    mission: MissionSummary,
}

#[derive(Deserialize)]
struct MissionPage {
    missions: Vec<MissionSummary>,
    total: i64,
}

#[async_trait]
impl MissionClient for HttpMission {
    async fn create(&self, mission: &NewMission) -> Result<MissionSummary> {
        let created: MissionCreated = self.0.post("/missions", mission).await?;
        Ok(created.mission)
    }

    async fn list(&self, issuer_type: &str, issuer_id: Uuid, status: &str, created_after: Option<time::OffsetDateTime>) -> Result<Vec<MissionSummary>> {
        let mut out = Vec::new();
        let limit = 100;
        loop {
            let path = format!(
                "/missions?issuerType={issuer_type}&issuerId={issuer_id}&status={status}&limit={limit}&offset={}",
                out.len()
            );
            let page: MissionPage = self.0.get(&path).await?;
            let n = page.missions.len();
            // Pages are ordered by creation date, newest first.
            let older = created_after.is_some_and(|after| page.missions.last().and_then(|m| m.created_at).is_some_and(|c| c < after));
            out.extend(page.missions);
            if n < limit || older || out.len() as i64 >= page.total {
                return Ok(out);
            }
        }
    }

    async fn cancel(&self, id: Uuid) -> Result<()> {
        let _: Value = self.0.post(&format!("/missions/{id}/cancel"), &json!({})).await?;
        Ok(())
    }
}

// ── Economie ─────────────────────────────────────────────────────────────────

struct HttpEconomie(Upstream);

#[derive(Deserialize)]
struct Accounts {
    accounts: Vec<Account>,
}

#[derive(Deserialize)]
struct Account {
    currency: String,
    balance: i64,
}

#[async_trait]
impl EconomieClient for HttpEconomie {
    async fn ensure_political_wallet(&self, entity_id: Uuid) -> Result<()> {
        let _: Value = self.0.put(&format!("/politics/{entity_id}/wallet"), &json!({})).await?;
        Ok(())
    }

    async fn political_balance(&self, entity_id: Uuid, currency: &str) -> Result<i64> {
        self.treasury_balance("politics", entity_id, currency).await
    }

    async fn treasury_balance(&self, holder_type: &str, id: Uuid, currency: &str) -> Result<i64> {
        let holders = if holder_type == "corporation" { "corporations" } else { "politics" };
        let acc: Accounts = self.0.get(&format!("/{holders}/{id}/wallet")).await?;
        Ok(acc.accounts.into_iter().find(|a| a.currency == currency).map(|a| a.balance).unwrap_or(0))
    }

    async fn fund(&self, power: Uuid, to_type: &str, to: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()> {
        let to = json!({ "type": if to_type == "corporation" { "corporation" } else { "political" }, "id": to });
        let body = json!({ "to": to, "amount": amount, "currency": currency, "externalId": key, "reference": reference });
        once(self.0.post(&format!("/politics/{power}/wallet/transfer"), &body).await)
    }

    async fn set_minting(&self, entity_id: Uuid, allow: bool, ceiling: Option<i64>) -> Result<()> {
        let mut body = json!({ "allowMinting": allow });
        if let Some(c) = ceiling {
            body["mintCeiling"] = json!(c);
        }
        let _: Value = self.0.put(&format!("/politics/{entity_id}/settings"), &body).await?;
        Ok(())
    }

    async fn mint(&self, entity_id: Uuid, amount: i64, currency: &str, reason: &str) -> Result<()> {
        let body = json!({ "amount": amount, "currency": currency, "reason": reason });
        let _: Value = self.0.post(&format!("/politics/{entity_id}/mint"), &body).await?;
        Ok(())
    }

    async fn debit_treasury(&self, entity_id: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()> {
        let body = json!({ "amount": amount, "currency": currency, "reference": reference, "externalId": format!("{key}:debit") });
        once(self.0.post(&format!("/politics/{entity_id}/wallet/debit"), &body).await)
    }

    async fn credit_player(&self, player: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()> {
        let body = json!({ "amount": amount, "currency": currency, "reference": reference, "externalId": format!("{key}:credit"), "type": "deposit" });
        once(self.0.post(&format!("/players/{player}/wallet/credit"), &body).await)
    }

    async fn credit_treasury(&self, entity_id: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()> {
        let body = json!({ "amount": amount, "currency": currency, "reference": reference, "externalId": format!("{key}:credit") });
        once(self.0.post(&format!("/politics/{entity_id}/wallet/credit"), &body).await)
    }

    async fn player_balance(&self, player: Uuid, currency: &str) -> Result<i64> {
        let acc: Accounts = self.0.get(&format!("/players/{player}/wallet")).await?;
        Ok(acc.accounts.into_iter().find(|a| a.currency == currency).map(|a| a.balance).unwrap_or(0))
    }

    async fn debit_player(&self, player: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()> {
        let body = json!({ "amount": amount, "currency": currency, "reference": reference, "externalId": format!("{key}:debit"), "type": "fee" });
        once(self.0.post(&format!("/players/{player}/wallet/debit"), &body).await)
    }
}

// ── Law ──────────────────────────────────────────────────────────────────────

struct HttpLaw(Upstream);

#[async_trait]
impl LawClient for HttpLaw {
    async fn set_places(&self, authority: Uuid, name: &str, places: &[GovernedPlace]) -> Result<()> {
        let places: Vec<Value> = places.iter().map(|p| json!({ "id": p.id, "name": p.name, "localId": p.own_power })).collect();
        let _: Value = self.0.put(&format!("/authorities/{authority}/places"), &json!({ "name": name, "places": places })).await?;
        Ok(())
    }

    async fn report_damage(&self, f: &DamageFact) -> Result<()> {
        let at = f.at.format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
        let body = json!({
            "key": f.key, "act": "damage", "placeId": f.village, "playerId": f.player, "objectId": f.object,
            "detection": "auto", "occurredAt": at, "measures": { "cost": f.cost, "object": f.kind },
        });
        let _: Value = self.0.post("/offences", &body).await?;
        Ok(())
    }
}

// ── Persistence ──────────────────────────────────────────────────────────────

struct HttpPersistence(Upstream);

#[derive(Deserialize)]
struct Item {
    object_type: String,
    #[serde(default)]
    object_uuid: Option<Uuid>,
    #[serde(default)]
    object_data: Value,
}

#[derive(Deserialize)]
struct ItemPage {
    items: Vec<Item>,
    total: Option<i64>,
}

#[async_trait]
impl PersistenceClient for HttpPersistence {
    async fn get_item(&self, uuid: Uuid) -> Result<Option<PoiSnapshot>> {
        let Some(item) = optional(self.0.get::<Item>(&format!("/items/{uuid}")).await)? else {
            return Ok(None);
        };
        Ok(Some(PoiItem { uuid, object_type: item.object_type, data: item.object_data }.snapshot()))
    }

    async fn list_items(&self, object_type: &str, parent_id: Uuid) -> Result<Vec<PoiItem>> {
        let mut out = Vec::new();
        let page_size = 200;
        for page in 1.. {
            let path = format!("/items?object_type={}&parent_id={parent_id}&page={page}&page_size={page_size}", enc(object_type));
            let res: ItemPage = self.0.get(&path).await?;
            let n = res.items.len();
            out.extend(res.items.into_iter().filter_map(|i| {
                Some(PoiItem { uuid: i.object_uuid?, object_type: i.object_type, data: i.object_data })
            }));
            if n < page_size || res.total.is_some_and(|t| out.len() as i64 >= t) {
                break;
            }
        }
        Ok(out)
    }

    async fn create_item(&self, item: &PoiItem) -> Result<()> {
        let body = json!({ "object_type": item.object_type, "object_uuid": item.uuid, "object_data": item.data });
        self.0.post::<_, Value>("/items", &body).await.map(|_| ())
    }

    async fn find_planet(&self, internal_name: &str) -> Result<Option<Uuid>> {
        let page_size = 200;
        let mut read = 0;
        for page in 1.. {
            let path = format!("/items?object_type={}&page={page}&page_size={page_size}", enc(super::PLANET_TYPE));
            let res: ItemPage = self.0.get(&path).await?;
            let n = res.items.len();
            read += n;
            let found = res.items.into_iter().find(|i| i.object_data["scenename"].as_str().is_some_and(|s| super::scene_name(s) == internal_name));
            if let Some(planet) = found {
                return Ok(planet.object_uuid);
            }
            if n < page_size || res.total.is_some_and(|t| read as i64 >= t) {
                break;
            }
        }
        Ok(None)
    }
}

/// A movement keyed by an `externalId`: the economy answers one it has already made with 409
/// `DUPLICATE_EXTERNAL_ID`, which for a replay is the answer hoped for.
fn once(res: Result<Value>) -> Result<()> {
    match res {
        Ok(_) => Ok(()),
        Err(e) if e.upstream_code() == Some("DUPLICATE_EXTERNAL_ID") => Ok(()),
        Err(e) => Err(e),
    }
}
