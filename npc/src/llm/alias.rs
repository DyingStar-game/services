//! What the model is shown of a player instead of their id (`DyingStar-LLM-recommandations.md` R27).

/// Stand-ins for the players' real ids: the model only ever sees `J` + a few hex digits of a
/// salted hash of the id, so a stable player identifier never leaves the client (external
/// provider, provider logs). The alias depends only on the player (and the salt), never on who
/// else is near: a player who leaves and comes back keeps it, and a note or a history line that
/// mentions it stays right. What the model writes is mapped back before validation.
pub struct Aliases(Vec<(String, String)>);

impl Aliases {
    pub fn new(salt: &str, ids: &[String]) -> Self {
        let mut seen: Vec<&String> = Vec::new();
        for id in ids.iter().filter(|i| !i.is_empty()) {
            if !seen.contains(&id) {
                seen.push(id);
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for id in seen {
            let d = crate::hash::stable_hash(&[salt, id]);
            // Four digits, more only if two players near each other collide.
            let alias = (4..=16)
                .map(|n| format!("J{:016x}", d)[..=n].to_string())
                .find(|a| out.iter().all(|(_, o)| o != a))
                .unwrap_or_else(|| format!("J{d:016x}"));
            out.push((id.clone(), alias));
        }
        Aliases(out)
    }

    /// The alias shown for `id`, if it is one of the players of this turn.
    pub fn alias_of(&self, id: &str) -> Option<&str> {
        self.0.iter().find(|(i, _)| i == id).map(|(_, a)| a.as_str())
    }

    /// Real ids -> aliases, in text shown to the model.
    pub fn hide(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |t, (id, alias)| t.replace(id.as_str(), alias))
    }

    /// Aliases -> real ids, in what the model wrote. Longest alias first (`J10` before `J1`);
    /// only whole tokens are replaced, so a word that merely contains `J1` is left alone.
    pub fn reveal(&self, text: &str) -> String {
        let mut order: Vec<&(String, String)> = self.0.iter().collect();
        order.sort_by_key(|(_, a)| std::cmp::Reverse(a.len()));
        let mut out = text.to_string();
        for (id, alias) in order {
            let mut res = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(i) = rest.find(alias.as_str()) {
                let before = rest[..i].chars().next_back();
                let after = rest[i + alias.len()..].chars().next();
                let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                res.push_str(&rest[..i]);
                res.push_str(if word(before) || word(after) { alias } else { id });
                rest = &rest[i + alias.len()..];
            }
            res.push_str(rest);
            out = res;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_and_reveals() {
        let a = Aliases::new("", &["uuid-a".into(), "uuid-b".into(), "uuid-a".into()]);
        let (ja, jb) = (a.alias_of("uuid-a").unwrap().to_string(), a.alias_of("uuid-b").unwrap().to_string());
        assert_ne!(ja, jb);
        assert_eq!(a.hide("Alice (uuid-a), Bob (uuid-b)"), format!("Alice ({ja}), Bob ({jb})"));
        assert_eq!(a.reveal(&format!("{{\"to\":\"{jb}\"}}")), "{\"to\":\"uuid-b\"}");
    }

    #[test]
    fn a_player_keeps_the_same_alias_whoever_is_near() {
        let alone = Aliases::new("s", &["uuid-a".into()]);
        let crowd = Aliases::new("s", &["uuid-z".into(), "uuid-a".into(), "uuid-y".into()]);
        assert_eq!(alone.alias_of("uuid-a"), crowd.alias_of("uuid-a"));
        let other_salt = Aliases::new("t", &["uuid-a".into()]);
        assert_ne!(alone.alias_of("uuid-a"), other_salt.alias_of("uuid-a"));
    }

    #[test]
    fn reveal_only_whole_tokens_and_long_aliases_first() {
        let a = Aliases(vec![("id-long".into(), "Jab12cd".into()), ("id-short".into(), "Jab12".into())]);
        assert_eq!(a.reveal("Jab12cd puis Jab12"), "id-long puis id-short");
        assert_eq!(a.reveal("MAJab12X Jab12x"), "MAJab12X Jab12x");
    }
}
