//! NPCs a client declares: a name (its client's, or generated), a Keycloak
//! account in group `npcs` with a random password, then the database row
//! (keyed by the Keycloak user id, the future JWT `sub`) held by the client's
//! token. A failed insert deletes the account again.

use rand::thread_rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};
use uuid::Uuid;

use crate::{
    crypto::random_password,
    db::{
        self,
        npcs::{NewNpc, NpcRow},
    },
    error::{NpcError, Result},
    keycloak::admin::NewUser,
    npc::{manager::NpcManager, names::generate_login},
};

/// What a client asks for when it declares an NPC (`docs/NPC_GATEWAY.md`).
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Declaration {
    /// Its names, chosen by its client; both absent = generated here.
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    /// Its planet (its clock); absent = the service's default.
    #[serde(default)]
    pub planet: Option<String>,
}

/// A name a client gives: letters (any alphabet), spaces, hyphens, apostrophes.
fn name_ok(n: &str) -> bool {
    let n = n.trim();
    (1..=32).contains(&n.chars().count()) && n.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\'' | '’'))
}

/// Create an NPC for token `owner`, as its client declared it: within the
/// token's limit, a name nobody has. Generated names clash rarely; a clash
/// draws again (up to 10 times).
pub async fn declare(mgr: &NpcManager, owner: Uuid, req: &Declaration, by: &str) -> Result<NpcRow> {
    // Checked again under a lock when the row goes in; this spares Keycloak.
    let t = db::gateway_tokens::get(mgr.pool(), owner).await?;
    if db::gateway_tokens::npcs(mgr.pool(), owner).await?.len() >= t.max_npcs as usize {
        return Err(NpcError::Conflict(format!("this token may hold {} NPCs", t.max_npcs)));
    }
    let (first, last) = pick_name(mgr, req).await?;
    let display = format!("{first} {last}");
    let password = random_password();

    // A login clash in Keycloak (409) draws another one.
    let mut created = None;
    for _ in 0..3 {
        let login = generate_login(&mut thread_rng());
        let user = NewUser {
            login: &login,
            first_name: &first,
            last_name: &last,
            display_name: &display,
            password: &password,
        };
        match mgr.kc.create_user(&user).await {
            Ok(id) => {
                created = Some((id, login));
                break;
            }
            Err(NpcError::Conflict(_)) => continue,
            Err(e) => return Err(e),
        }
    }
    let (id, login) = created.ok_or_else(|| NpcError::Conflict("no free login after 3 tries".into()))?;

    let row = async {
        let sealed = mgr.passwords.seal(id, &password)?;
        let new = NewNpc {
            id,
            login: login.clone(),
            password_enc: sealed,
            first_name: first.clone(),
            last_name: last.clone(),
            display_name: display.clone(),
            planet: req.planet.clone().map(|p| p.trim().to_string()).filter(|p| !p.is_empty() && p.len() <= 64),
            created_by: Some(by.to_string()),
        };
        let mut tx = mgr.pool().begin().await?;
        let row = db::npcs::insert(&mut *tx, &new).await?;
        db::gateway_tokens::take(&mut tx, owner, id).await?;
        tx.commit().await?;
        Ok::<_, NpcError>(row)
    }
    .await;

    match row {
        Ok(row) => {
            info!(login = %row.login, name = %row.display_name, token = %owner, "NPC declared");
            mgr.events().info(
                row.id,
                "declared",
                format!("{} declared by {by} ({})", row.display_name, row.login),
                Some(json!({ "token": owner })),
            );
            Ok(row)
        }
        Err(e) => {
            warn!(%login, error = %e, "NPC row insert failed; deleting its Keycloak account");
            if let Err(e2) = mgr.kc.delete_user(id).await {
                warn!(%login, error = %e2, "could not delete the orphan Keycloak account");
            }
            Err(e)
        }
    }
}

/// Whether an NPC may be declared under this name: a first and a last name of
/// the allowed letters, no NPC of the game named so (whoever holds it).
pub async fn name_free(mgr: &NpcManager, first: &str, last: &str) -> Result<()> {
    if !name_ok(first) || !name_ok(last) {
        return Err(NpcError::BadRequest(
            "firstName and lastName: 1 to 32 letters, spaces, hyphens or apostrophes each".into(),
        ));
    }
    if db::npcs::display_name_taken(mgr.pool(), &format!("{first} {last}")).await? {
        return Err(NpcError::Conflict(format!("an NPC is already named {first} {last}")));
    }
    Ok(())
}

/// A name nobody has, drawn like a generated NPC's (`Prénom Nom`), to propose to its client.
pub async fn suggest_name(mgr: &NpcManager) -> Result<String> {
    for _ in 0..10 {
        let (first, last) = mgr.names.generate();
        if name_ok(&first)
            && name_ok(&last)
            && !db::npcs::display_name_taken(mgr.pool(), &format!("{first} {last}")).await?
        {
            return Ok(format!("{first} {last}"));
        }
    }
    Err(NpcError::Conflict("no free name found after 10 tries".into()))
}

async fn pick_name(mgr: &NpcManager, req: &Declaration) -> Result<(String, String)> {
    if req.first_name.is_some() || req.last_name.is_some() {
        let first = req.first_name.clone().unwrap_or_default().trim().to_string();
        let last = req.last_name.clone().unwrap_or_default().trim().to_string();
        name_free(mgr, &first, &last).await?;
        return Ok((first, last));
    }
    for _ in 0..10 {
        let (first, last) = mgr.names.generate();
        if !db::npcs::display_name_taken(mgr.pool(), &format!("{first} {last}")).await? {
            return Ok((first, last));
        }
    }
    Err(NpcError::Conflict("no free generated name after 10 tries".into()))
}

/// How often a client may rename one of its NPCs: a name is how players know
/// it, and how they report it.
pub const CLIENT_RENAME_EVERY: time::Duration = time::Duration::hours(24);

/// Who renames: its client (by its token) or a staff member.
pub enum Renamer<'a> {
    /// The token that holds it; rate-limited.
    Client {
        token: Uuid,
        label: &'a str,
    },
    Staff(&'a str),
}

/// Rename an NPC in game: its account (Keycloak) and its row, its history kept
/// (`npc_names`). Its moderation follows it (by its id): a quarantined or banned
/// NPC keeps its name, and its client renames it once a day at most. Its session
/// ends, so that it comes back under the new name.
pub async fn rename(mgr: &NpcManager, npc: Uuid, first: &str, last: &str, who: Renamer<'_>) -> Result<NpcRow> {
    let (first, last) = (first.trim(), last.trim());
    let mut row = db::npcs::require(mgr.pool(), npc).await?;
    let new = format!("{first} {last}");
    let by_client = matches!(who, Renamer::Client { .. });
    if let Renamer::Client { token, .. } = &who {
        if db::gateway_tokens::owner(mgr.pool(), npc).await? != Some(*token) {
            return Err(NpcError::NotFound(format!("NPC {npc} of this token")));
        }
        let m = db::moderation::get(mgr.pool(), npc).await?;
        if m.quarantined || m.banned {
            return Err(NpcError::Forbidden("a sanctioned NPC keeps its name".into()));
        }
        if let Some(at) = db::npcs::last_client_rename(mgr.pool(), npc).await? {
            if time::OffsetDateTime::now_utc() - at < CLIENT_RENAME_EVERY {
                return Err(NpcError::Conflict("renamed less than 24 hours ago".into()));
            }
        }
    }
    if row.display_name == new {
        return Ok(row);
    }
    // Free, unless only its case changes.
    if row.display_name.to_lowercase() == new.to_lowercase() {
        if !name_ok(first) || !name_ok(last) {
            return Err(NpcError::BadRequest(
                "firstName and lastName: 1 to 32 letters, spaces, hyphens or apostrophes each".into(),
            ));
        }
    } else {
        name_free(mgr, first, last).await?;
    }
    mgr.kc.update_profile(npc, first, last, &new).await?;
    let old = std::mem::replace(&mut row.display_name, new.clone());
    row.first_name = first.to_string();
    row.last_name = last.to_string();
    let row = db::npcs::save(mgr.pool(), &row).await?;
    let by = match who {
        Renamer::Client { label, .. } => format!("token {label}"),
        Renamer::Staff(s) => s.to_string(),
    };
    db::npcs::name_changed(mgr.pool(), npc, &old, &new, &by, by_client).await?;
    mgr.events().info(npc, "renamed", format!("{old} → {new}, by {by}"), None);
    // The name is in its token: logged in again, it comes back under the new one.
    mgr.svc.tokens.forget(npc).await;
    Ok(row)
}

/// A client lets one of its NPCs go: its account and its row are deleted.
pub async fn release(mgr: &NpcManager, owner: Uuid, npc: Uuid) -> Result<()> {
    if db::gateway_tokens::owner(mgr.pool(), npc).await? != Some(owner) {
        return Err(NpcError::NotFound(format!("NPC {npc} of this token")));
    }
    mgr.delete_npc(npc).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_client_may_give() {
        for ok in ["Élodie", "Jean-Marc", "O'Brien", "Zoë Anne", "Владимир"] {
            assert!(name_ok(ok), "{ok}");
        }
        for bad in ["", " ", "R2D2", "x<script>", &"a".repeat(33), "Jean\nMarc"] {
            assert!(!name_ok(bad), "{bad}");
        }
    }
}
