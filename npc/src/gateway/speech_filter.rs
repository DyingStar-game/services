//! What an NPC may not say, whatever its client's model writes. A list of words and
//! phrases the admins keep in the database (`/api/admin/speech-blocklist`): no model, the
//! same on every client. An act that says one is refused (`blocked words`) and the
//! refusal is counted like the others.

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock, RwLock},
};

use crate::dialogue::normalize;

static GLOBAL: LazyLock<RwLock<Arc<SpeechFilter>>> = LazyLock::new(Default::default);

#[derive(Debug, Default)]
pub struct SpeechFilter {
    /// Each entry: the words of a phrase, normalised (no accents, lower case).
    phrases: Vec<Vec<String>>,
    /// The same entries squeezed (no spaces, no repeated letters), for `p r o u t` and `prouuut`.
    squeezed: HashSet<String>,
}

/// `prouuut` → `prout`, spaces dropped.
fn squeeze(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_whitespace()) {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Digits and symbols standing for letters (`m3rde`), after normalisation has kept the digits.
fn unleet(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0' => 'o',
            '1' => 'i',
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '7' => 't',
            c => c,
        })
        .collect()
}

impl SpeechFilter {
    /// From the admins' list (one entry per phrase).
    pub fn from_phrases<'a>(phrases: impl IntoIterator<Item = &'a str>) -> Self {
        let mut f = Self::default();
        for line in phrases {
            let n = normalize(line);
            let words: Vec<String> = n.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
            if words.is_empty() {
                continue;
            }
            // A phrase of 6 letters or more is also caught squeezed inside a longer run of
            // letters (`prouuuut`, `p.r.o.u.t`); a shorter one only as whole words, so it
            // never fires inside an innocent word.
            let sq = squeeze(&n);
            if sq.chars().count() >= 6 {
                f.squeezed.insert(sq);
            }
            f.phrases.push(words);
        }
        f
    }

    /// From text, one entry per line (`#` starts a comment): for the tests.
    #[cfg(test)]
    pub fn parse(text: &str) -> Self {
        Self::from_phrases(text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')))
    }

    /// The one the gateway uses; empty until the first load.
    pub fn global() -> Arc<Self> {
        Arc::clone(&GLOBAL.read().unwrap())
    }

    /// Put the list the admins keep in force.
    pub async fn reload(pool: &sqlx::PgPool) -> crate::error::Result<usize> {
        let rows = crate::db::speech::list(pool).await?;
        let f = Self::from_phrases(rows.iter().map(|e| e.phrase.as_str()));
        let n = rows.len();
        *GLOBAL.write().unwrap() = Arc::new(f);
        Ok(n)
    }

    /// Keep the list in force fresh, so a change made through another replica is seen.
    pub fn spawn_refresh(pool: sqlx::PgPool) {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tick.tick().await;
                if let Err(e) = Self::reload(&pool).await {
                    tracing::warn!(error = %e, "cannot reload the speech blocklist");
                }
            }
        });
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty()
    }

    /// Does this text say something on the list?
    pub fn blocks(&self, text: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        for form in [normalize(text), normalize(&unleet(&text.to_lowercase()))] {
            let words: Vec<&str> = form.split(' ').filter(|w| !w.is_empty()).collect();
            let hit = self
                .phrases
                .iter()
                .any(|p| !p.is_empty() && words.windows(p.len()).any(|w| w.iter().zip(p).all(|(a, b)| a == b)));
            if hit {
                return true;
            }
            let sq = squeeze(&form);
            if self.squeezed.iter().any(|s| sq.contains(s.as_str())) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> SpeechFilter {
        SpeechFilter::parse("# commentaire\n\nmerdique\nva te faire voir\npoubelle\n")
    }

    #[test]
    fn an_empty_list_blocks_nothing() {
        assert!(!SpeechFilter::default().blocks("n'importe quoi"));
        assert!(!SpeechFilter::parse("# rien\n").blocks("n'importe quoi"));
    }

    #[test]
    fn a_listed_word_or_phrase_is_blocked_whatever_the_case_and_accents() {
        let f = filter();
        assert!(f.blocks("Tu es MERDIQUE !"));
        assert!(f.blocks("Va te faire voir, toi."));
        assert!(f.blocks("la poubelle est pleine"));
    }

    #[test]
    fn stretched_spaced_and_leet_spellings_are_blocked() {
        let f = filter();
        assert!(f.blocks("merrrdique"));
        assert!(f.blocks("m e r d i q u e"));
        assert!(f.blocks("m3rdique"));
    }

    #[test]
    fn innocent_text_passes() {
        let f = filter();
        assert!(!f.blocks("Bonjour, bienvenue au village !"));
        assert!(!f.blocks("va te faire un thé"));
        // A phrase is not matched word by word apart.
        assert!(!f.blocks("je vais te voir pour te faire plaisir"));
    }

    #[test]
    fn a_short_entry_is_only_a_whole_word() {
        let f = SpeechFilter::parse("con\n");
        assert!(f.blocks("quel con"));
        assert!(!f.blocks("la conversation continue"));
    }
}
