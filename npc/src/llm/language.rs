//! Which language a phrase is in, told by its commonest words: enough to catch a model that drifts from the player's.

/// `fr` of `fr`, `fr_FR` or `fr-FR`.
pub fn primary(lang: &str) -> String {
    lang.split(['-', '_']).next().unwrap_or_default().to_lowercase()
}

/// Whether two different words of `words` are in `text`. A word with an apostrophe counts whole ("i'll") or by its
/// parts ("l'est"), once.
fn two_of(words: &[&str], text: &str) -> bool {
    let text = text.to_lowercase().replace('’', "'");
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter_map(|w| words.iter().find(|k| **k == w || w.split('\'').any(|part| part == **k)))
        .collect::<std::collections::HashSet<_>>()
        .len()
        >= 2
}

/// Whether a reply is in English: two common English words that are not French too (« but », « me ») are enough.
pub fn looks_english(text: &str) -> bool {
    const WORDS: [&str; 14] =
        ["the", "you", "i", "what", "can't", "and", "with", "your", "follow", "are", "is", "this", "have", "to"];
    two_of(&WORDS, text)
}

/// Whether a reply is in Spanish: two common Spanish words that neither French nor English has.
pub fn looks_spanish(text: &str) -> bool {
    const WORDS: [&str; 24] = [
        "el", "los", "pero", "como", "todos", "aquí", "está", "estoy", "eres", "soy", "muy", "qué", "dónde", "hola",
        "oye", "trabajo", "yo", "del", "esta", "hay", "para", "por", "gracias", "eso",
    ];
    two_of(&WORDS, text)
}

/// The language a reply should have been in, when it plainly is in another (« en français »). The languages the models
/// drift to, French, English and Spanish, are told.
pub fn wrong_language(text: &str, lang: Option<&str>, heard: &str) -> Option<&'static str> {
    let lang = lang.map(primary);
    let lang = lang.as_deref();
    let english = player_speaks_english(lang, heard);
    let spanish = match lang {
        Some(l) => l == "es",
        None => looks_spanish(heard),
    };
    // The characters are written in French: a game known to be in another language is the only one to refuse it.
    let french = lang.is_none_or(|l| l == "fr");
    if (english || !looks_english(text)) && (spanish || !looks_spanish(text)) && (french || !looks_french(text)) {
        return None;
    }
    Some(match lang {
        Some("fr") => "en français",
        Some("en") => "en anglais",
        Some("es") => "en espagnol",
        None if spanish => "en espagnol",
        None if heard.trim().is_empty() || looks_french(heard) => "en français",
        _ => "dans la langue du joueur",
    })
}

/// Whether a phrase is French: two common French words.
pub fn looks_french(text: &str) -> bool {
    const WORDS: [&str; 19] = [
        "le", "la", "les", "je", "tu", "de", "des", "un", "une", "est", "que", "pas", "pour", "et", "suis", "ça",
        "bonjour", "salut", "vous",
    ];
    two_of(&WORDS, text)
}

/// Whether a French phrase says « vous » (`Some(true)`) or « tu » (`Some(false)`) to who hears it; `None`: neither, or both.
pub fn says_vous(text: &str) -> Option<bool> {
    const VOUS: [&str; 5] = ["vous", "votre", "vos", "vôtre", "vôtres"];
    const TU: [&str; 9] = ["tu", "te", "t", "toi", "ton", "ta", "tes", "tien", "tienne"];
    let text = text.to_lowercase();
    let has = |words: &[&str]| text.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w));
    match (has(&VOUS), has(&TU)) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// `name`, the speaker's own, as it is written: after their first name, a small model garbles the family name
/// (« Camila Volk_not » for « Camila Volkov »).
pub fn mend_own_name(text: &str, name: &str) -> String {
    let Some((first, family)) = name.split_once(' ') else { return text.to_string() };
    let start: String = family.chars().take(3).collect();
    let mut words: Vec<String> = text.split(' ').map(str::to_string).collect();
    for i in 1..words.len() {
        let word = words[i].trim_end_matches(|c: char| !c.is_alphanumeric());
        if words[i - 1] == first && word != family && word.starts_with(&start) {
            words[i] = format!("{family}{}", &words[i][word.len()..]);
        }
    }
    words.join(" ")
}

/// Asked « je cherchais quoi ? », a small model answers « Je cherchais un camion », as if of itself: « Tu cherchais ».
/// Only when the answer opens with the very verb of the question, written alike for « je » and « tu ».
pub fn mend_echo(answer: &str, asked: &str) -> String {
    let Some(rest) = answer.strip_prefix("Je ") else { return answer.to_string() };
    let verb = rest.split(|c: char| !c.is_alphabetic()).next().unwrap_or_default();
    let alike = verb.chars().count() > 2 && (verb.ends_with('s') || verb.ends_with('x')) && verb != "suis";
    let asked = asked.to_lowercase();
    let own = asked.contains('?') && format!(" {asked} ").contains(&format!(" je {verb} "));
    if alike && own {
        let rest = rest.replace(" mon ", " ton ").replace(" ma ", " ta ").replace(" mes ", " tes ");
        return format!("Tu {rest}");
    }
    answer.to_string()
}

/// French elisions left before a consonant (« d'particulier »: Qwen elides, then changes its mind) written in full.
/// Short words are left alone: « d'la » is how some speak.
pub fn mend_elision(text: &str) -> String {
    // « rien d'特别 »: the one word Qwen leaves in Chinese again and again, in this very place.
    let text = ["d'特别", "d’特别", "d特别"].iter().fold(text.to_string(), |t, w| t.replace(w, "de particulier"));
    // « Comment peux-je t'aider ? »: nobody says it.
    let text = text.replace("peux-je", "puis-je").replace("Peux-je", "Puis-je");
    const VOWELS: &str = "aeiouyhàâäæéèêëîïôöœùûü";
    let mend = |word: &str| -> Option<String> {
        let (head, rest) = word.split_once(['\'', '’'])?;
        if !["d", "l", "qu"].contains(&head.to_lowercase().as_str()) {
            return None;
        }
        let first = rest.chars().next()?.to_lowercase().next()?;
        let consonant = first.is_alphabetic() && !VOWELS.contains(first);
        (consonant && rest.chars().filter(|c| c.is_alphabetic()).count() > 3).then(|| format!("{head}e {rest}"))
    };
    text.split(' ').map(|w| mend(w).unwrap_or_else(|| w.to_string())).collect::<Vec<_>>().join(" ")
}

/// The Chinese, Japanese or Korean word that slipped into a reply to somebody who plays in another language (Qwen drops
/// one in a French sentence).
pub fn foreign_word(text: &str, lang: Option<&str>) -> Option<String> {
    let foreign = |c: &char| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}');
    if matches!(lang, Some(l) if ["zh", "ja", "ko"].iter().any(|k| l.starts_with(k))) {
        return None;
    }
    let word: String = text.chars().skip_while(|c| !foreign(c)).take_while(foreign).collect();
    (!word.is_empty()).then_some(word)
}

/// Whether an English reply suits the player: their game is set to English (`lang`, as their client sent it), or,
/// when the client did not say, their line is not plainly French. Only English is told from a reply (the drift of the
/// models), so a player in any other language is answered in it.
pub fn player_speaks_english(lang: Option<&str>, heard: &str) -> bool {
    match lang {
        Some(l) => primary(l) == "en",
        // Nothing heard yet (a greeting): French, as the characters are written.
        None => !heard.trim().is_empty() && !looks_french(heard),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_player_asks_of_themselves_is_answered_of_them() {
        assert_eq!(mend_echo("Je cherchais mon camion.", "Je cherchais quoi, déjà ?"), "Tu cherchais ton camion.");
        assert_eq!(mend_echo("Je dois finir.", "Tu dois partir ?"), "Je dois finir.", "asked of the NPC");
        assert_eq!(mend_echo("Je suis garagiste.", "Je suis où ?"), "Je suis garagiste.");
        assert_eq!(mend_echo("Tu cherchais un camion.", "Je cherchais quoi ?"), "Tu cherchais un camion.");
    }

    #[test]
    fn a_garbled_family_name_is_mended_after_the_first_name_only() {
        let mend = |t| mend_own_name(t, "Camila Volkov");
        assert_eq!(mend("Je m’appelle Camila Volk_not. Je travaille."), "Je m’appelle Camila Volkov. Je travaille.");
        assert_eq!(mend("Moi, c'est Camila Volkov !"), "Moi, c'est Camila Volkov !");
        assert_eq!(mend("Camila vole. Un Volkan ?"), "Camila vole. Un Volkan ?");
        assert_eq!(mend_own_name("Je suis Parleur", "Parleur"), "Je suis Parleur");
    }

    #[test]
    fn a_chinese_word_is_foreign_except_to_who_plays_in_it() {
        assert_eq!(foreign_word("Il n'y a rien d'特别 ici", Some("fr")).as_deref(), Some("特别"));
        assert!(foreign_word("rien d'特别", None).is_some());
        assert!(foreign_word("这里没有", Some("zh_CN")).or(foreign_word("Ça va, « l'été »…", Some("fr"))).is_none());
    }

    #[test]
    fn a_reply_in_another_language_than_the_player_s_is_told_with_the_one_to_use() {
        let spanish = "Oye, trabajo en las minas, como todos.";
        assert_eq!(wrong_language(spanish, Some("fr"), "Je travaille."), Some("en français"));
        assert_eq!(wrong_language(spanish, Some("en"), "Hello"), Some("en anglais"));
        assert_eq!(wrong_language(spanish, Some("es"), "¿Trabajas?"), None);
        assert_eq!(wrong_language(spanish, None, "Hola, ¿dónde está el puerto?"), None);
        assert_eq!(wrong_language("I work in the mines with you.", Some("es"), "¿Trabajas?"), Some("en espagnol"));
        assert_eq!(wrong_language("I work in the mines with you.", None, ""), Some("en français"));
        for french in [
            "Le dépôt est derrière la mairie, tu le verras bien.",
            "Bien sûr, une minute. Los Angeles ? Connais pas.",
            "J'ai un pull en laine, et toi ?",
            "Ça me va, laisse-moi me reposer.",
            "Le but, c'est de me suivre.",
        ] {
            assert_eq!(wrong_language(french, Some("fr"), "Bonjour"), None, "{french}");
        }
        assert_eq!(wrong_language("You can follow me.", Some("en"), "Hi"), None);
        let french = "Tu travailles, tu parles, et tu regardes le ciel.";
        assert_eq!(wrong_language(french, Some("en"), "What do people do?"), Some("en anglais"));
        assert_eq!(wrong_language(french, None, "What do people do?"), None, "not known for sure");
        assert_eq!(wrong_language("You can follow me.", Some("en_GB"), "Hi"), None);
        assert_eq!(wrong_language("You can follow me.", Some("fr_FR"), "Salut"), Some("en français"));
    }

    #[test]
    fn english_suits_a_player_whose_game_is_in_english_or_who_does_not_write_french() {
        assert!(player_speaks_english(Some("en"), "Je cherche le port."), "the game's language comes first");
        assert!(!player_speaks_english(Some("es"), "Where is the port?"), "a Spanish game is not answered in English");
        assert!(!player_speaks_english(None, "Je cherche le port, tu sais ?"));
        assert!(player_speaks_english(None, "Where is the port?"));
    }

    #[test]
    fn vous_and_tu_are_told_apart() {
        assert_eq!(says_vous("Bonjour, vous êtes qui ici ?"), Some(true));
        assert_eq!(says_vous("Qu'est-ce que t'as entendu, toi ?"), Some(false));
        assert_eq!(says_vous("Et il y a quoi à voir dans le coin ?"), None);
        assert_eq!(says_vous("What do you want?"), None);
    }

    #[test]
    fn an_elision_before_a_consonant_is_written_in_full_and_the_others_are_left() {
        assert_eq!(
            mend_elision("Il n'y a rien d'particulier, juste l'village."),
            "Il n'y a rien de particulier, juste le village."
        );
        assert_eq!(mend_elision("Qu'personne n'entre !"), "Que personne n'entre !");
        assert_eq!(mend_elision("Comment peux-je t'aider ?"), "Comment puis-je t'aider ?");
        assert_eq!(
            mend_elision("Il n'y a rien d特别, juste le garage."),
            "Il n'y a rien de particulier, juste le garage."
        );
        for fine in [
            "L'eau d'hier, qu'elle aime.",
            "J'suis d'la mine, t'sais.",
            "D'où ? D'yeux.",
            "It's what I'd like, don't",
            "l'",
        ] {
            assert_eq!(mend_elision(fine), fine);
        }
    }

    #[test]
    fn french_is_told_from_two_common_words() {
        assert!(looks_french("Je suis prête, suivons-le."));
        assert!(!looks_french("Hello, where is the port?"));
    }
}
