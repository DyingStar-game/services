//! What a character says with no model and no written dialogue, in the language of the player's game.

use crate::llm::language::primary;

/// Variants by language; the first language is for a player whose own is missing.
pub type Lines = [(&'static str, &'static [&'static str])];

/// Said to a player no answer is coming for: asked to say it again, which gives the model another chance.
pub const LOST_THREAD: &Lines = &[
    ("fr", &["Pardon, tu disais ?", "Excuse-moi, j'avais la tête ailleurs. Tu disais ?", "Hein ? Redis-moi ça."]),
    ("en", &["Sorry, you were saying?", "Sorry, my mind was elsewhere. What was that?", "Hm? Say that again."]),
    ("es", &["Perdona, ¿decías?", "Disculpa, estaba pensando en otra cosa. ¿Qué decías?", "¿Eh? Repítemelo."]),
    ("de", &["Wie bitte?", "Entschuldige, ich war in Gedanken. Was hast du gesagt?", "Hm? Sag das noch mal."]),
];

/// Said to a player who waits for their turn while the character answers another.
pub const ONE_MOMENT: &Lines = &[
    ("fr", &["Une seconde.", "Attends, je finis.", "Je suis à toi tout de suite."]),
    ("en", &["One second.", "Hold on, let me finish.", "I'll be right with you."]),
    ("es", &["Un segundo.", "Espera, ya termino.", "Enseguida estoy contigo."]),
    ("de", &["Einen Moment.", "Warte, ich bin gleich fertig.", "Ich bin gleich bei dir."]),
];

/// The player walks off without an answer to what they were asked.
pub const NO_ANSWER: &Lines = &[
    ("fr", &["Hé, attends ! Tu ne m'as pas répondu.", "Tu t'en vas ? Je t'ai posé une question."]),
    ("en", &["Hey, wait! You didn't answer me.", "Leaving? I asked you something."]),
    ("es", &["¡Eh, espera! No me has contestado.", "¿Te vas? Te he hecho una pregunta."]),
    ("de", &["Hey, warte! Du hast mir nicht geantwortet.", "Du gehst? Ich habe dich etwas gefragt."]),
];

/// They followed the player for a while with nothing said.
pub const MUST_GO_BACK: &Lines = &[
    ("fr", &["Bon, je dois y retourner.", "Je te laisse, on m'attend."]),
    ("en", &["Well, I have to get back.", "I'll leave you here, I'm expected."]),
    ("es", &["Bueno, tengo que volver.", "Te dejo, me esperan."]),
    ("de", &["So, ich muss zurück.", "Ich lass dich hier, man wartet auf mich."]),
];

/// The siren sounds: said to the player before leaving for shelter.
pub const STORM_COMING: &Lines = &[
    ("fr", &["La sirène ! Une tempête arrive, il faut s'abriter. On se reparle après."]),
    ("en", &["The siren! A storm is coming, take shelter. We'll talk later."]),
    ("es", &["¡La sirena! Viene una tormenta, hay que refugiarse. Luego hablamos."]),
    ("de", &["Die Sirene! Ein Sturm kommt, wir müssen in Deckung. Wir reden später."]),
];

/// The storm is on the village: said to the player before leaving for shelter.
pub const STORM_HERE: &Lines = &[
    ("fr", &["La tempête est là, ne restons pas dehors ! On se reparle après."]),
    ("en", &["The storm is on us, don't stay outside! We'll talk later."]),
    ("es", &["¡La tormenta está aquí, no te quedes fuera! Luego hablamos."]),
    ("de", &["Der Sturm ist da, bleib nicht draußen! Wir reden später."]),
];

/// Said on their own to a player who comes near.
pub const HELLO: &Lines = &[
    ("fr", &["Bonjour.", "Salut."]),
    ("en", &["Hello.", "Hi."]),
    ("es", &["Hola.", "Buenas."]),
    ("de", &["Hallo.", "Guten Tag."]),
];

/// The `turn`-th variant of `lines`, in turn, in the language `lang` (`fr` or `fr-FR`).
pub fn pick(lines: &Lines, lang: Option<&str>, turn: usize) -> &'static str {
    let lang = lang.map(primary).unwrap_or_default();
    let own = lines.iter().find(|(l, _)| *l == lang).unwrap_or(&lines[0]).1;
    own[turn % own.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_in_the_language_of_the_player_and_the_variants_come_in_turn() {
        assert_eq!(pick(LOST_THREAD, Some("en-GB"), 0), "Sorry, you were saying?");
        assert_eq!(pick(LOST_THREAD, Some("fr_FR"), 2), "Hein ? Redis-moi ça.");
        assert_eq!(pick(LOST_THREAD, Some("es"), 3), "Perdona, ¿decías?", "round again");
        assert_eq!(pick(ONE_MOMENT, Some("pt"), 0), "Une seconde.", "French for want of better");
        assert_eq!(pick(STORM_HERE, None, 7), STORM_HERE[0].1[0]);
    }

    #[test]
    fn every_line_exists_in_every_language() {
        for lines in [LOST_THREAD, ONE_MOMENT, STORM_COMING, STORM_HERE] {
            assert_eq!(lines.iter().map(|(l, _)| *l).collect::<Vec<_>>(), ["fr", "en", "es", "de"]);
            assert!(lines.iter().all(|(_, v)| !v.is_empty() && v.iter().all(|l| !l.trim().is_empty())));
        }
    }
}
