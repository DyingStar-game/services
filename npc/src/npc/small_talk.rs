//! What a citizen of the crowd answers with no model: the few things anybody is asked, from what they are. The model
//! says it better; without it they are still somebody, not a « sorry, you were saying? » said over and over.

use super::lines::{pick, Lines};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Name,
    Work,
    News,
    Farewell,
    Greeting,
}

/// What gives a question away, any language: the first line that matches wins, so a hello that asks a name asks a name.
const CLUES: [(Asked, &[&str]); 5] = [
    (
        Asked::Name,
        &[
            "t'appelles",
            "vous appelez",
            "ton nom",
            "votre nom",
            "ton prénom",
            "votre prénom",
            "qui es-tu",
            "qui es tu",
            "tu es qui",
            "t'es qui",
            "qui êtes-vous",
            "your name",
            "who are you",
            "te llamas",
            "tu nombre",
            "quién eres",
            "heißt du",
            "dein name",
            "wer bist du",
        ],
    ),
    (
        Asked::Work,
        &[
            "travail",
            "métier",
            "boulot",
            "tu fais quoi",
            "fais quoi dans la vie",
            "your job",
            "you work",
            "for a living",
            "trabaj",
            "arbeit",
            "beruf",
        ],
    ),
    (Asked::News, &["quoi de neuf", "what's new", "any news", "qué hay de nuevo", "was gibt's neues"]),
    (
        Asked::Farewell,
        &[
            "au revoir",
            "à bientôt",
            "à plus",
            "bonne journée",
            "bonne soirée",
            "goodbye",
            "bye",
            "see you",
            "adiós",
            "hasta luego",
            "tschüss",
            "auf wiedersehen",
        ],
    ),
    (Asked::Greeting, &["bonjour", "salut", "bonsoir", "hello", "good morning", "hola", "buenos", "hallo", "guten"]),
];

pub fn asked(line: &str) -> Option<Asked> {
    let line = line.to_lowercase().replace('’', "'");
    CLUES.iter().find(|(_, clues)| clues.iter().any(|c| line.contains(c))).map(|(a, _)| *a)
}

const NAME: &Lines = &[
    ("fr", &["Je m'appelle {name}.", "Moi, c'est {name}."]),
    ("en", &["My name is {name}.", "I'm {name}."]),
    ("es", &["Me llamo {name}.", "Soy {name}."]),
    ("de", &["Ich heiße {name}.", "Ich bin {name}."]),
];
const FAREWELL: &Lines = &[
    ("fr", &["À bientôt.", "Bonne route."]),
    ("en", &["See you.", "Take care."]),
    ("es", &["Hasta luego.", "Cuídate."]),
    ("de", &["Bis bald.", "Mach's gut."]),
];
const NEWS: &Lines = &[
    ("fr", &["Pas grand-chose. Le travail, comme tous les jours.", "Rien de spécial, c'est calme."]),
    ("en", &["Not much. Work, same as every day.", "Nothing special, it's quiet."]),
    ("es", &["Poca cosa. El trabajo, como siempre.", "Nada especial, está tranquilo."]),
    ("de", &["Nicht viel. Arbeit, wie jeden Tag.", "Nichts Besonderes, es ist ruhig."]),
];
const GREETING: &Lines = &[
    ("fr", &["Bonjour.", "Salut."]),
    ("en", &["Hello.", "Hi there."]),
    ("es", &["Hola.", "Buenas."]),
    ("de", &["Hallo.", "Guten Tag."]),
];
const AT_THE_DEPOT: &Lines = &[
    ("fr", &["Je travaille au dépôt de marchandises."]),
    ("en", &["I work at the cargo depot."]),
    ("es", &["Trabajo en el depósito de mercancías."]),
    ("de", &["Ich arbeite im Warenlager."]),
];
const AT_THE_GARAGE: &Lines = &[
    ("fr", &["Je travaille au garage."]),
    ("en", &["I work at the garage."]),
    ("es", &["Trabajo en el garaje."]),
    ("de", &["Ich arbeite in der Garage."]),
];
const AT_THE_MINE: &Lines = &[
    ("fr", &["Je travaille à la mine."]),
    ("en", &["I work at the mine."]),
    ("es", &["Trabajo en la mina."]),
    ("de", &["Ich arbeite in der Mine."]),
];
const AROUND: &Lines = &[
    ("fr", &["Je travaille ici, au village."]),
    ("en", &["I work here, in the village."]),
    ("es", &["Trabajo aquí, en el pueblo."]),
    ("de", &["Ich arbeite hier im Dorf."]),
];

fn work(workplace: Option<&str>) -> &'static Lines {
    match workplace {
        Some("cargo_depot") => AT_THE_DEPOT,
        Some("garage") => AT_THE_GARAGE,
        Some(w) if w.starts_with("mine_") || w == "changing_rooms" => AT_THE_MINE,
        _ => AROUND,
    }
}

/// What `name`, who works at `workplace` (the scene of a building), answers to `line`; `None`: nothing written for it.
pub fn answer(line: &str, name: &str, workplace: Option<&str>, lang: Option<&str>, turn: usize) -> Option<String> {
    let lines = match asked(line)? {
        Asked::Name => NAME,
        Asked::Work => work(workplace),
        Asked::News => NEWS,
        Asked::Farewell => FAREWELL,
        Asked::Greeting => GREETING,
    };
    Some(pick(lines, lang, turn).replace("{name}", name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_few_things_anybody_is_asked_are_answered() {
        let say = |line, lang| answer(line, "Chen Dupont", Some("garage"), Some(lang), 0);
        assert_eq!(say("Bonjour ! Comment tu t’appelles ?", "fr").as_deref(), Some("Je m'appelle Chen Dupont."));
        assert_eq!(say("Tu travailles où ?", "fr").as_deref(), Some("Je travaille au garage."));
        assert_eq!(say("Hello there", "en").as_deref(), Some("Hello."));
        assert_eq!(say("Merci, à bientôt !", "fr").as_deref(), Some("À bientôt."));
        assert_eq!(say("Il fait chaud", "fr"), None);
        assert_eq!(work(Some("mine_portal")), AT_THE_MINE);
        assert_eq!(work(None), AROUND);
    }
}
