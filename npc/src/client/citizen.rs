//! A citizen of a village's background crowd lent to a talking NPC: who they are, drawn from the village's seed and
//! their number alone, so the same citizen is the same person at every meeting, whichever parleur plays them.
//!
//! The game server tells the NPC it is lent by setting its `lent` property (relayed by the gateway as `Me.lent`):
//! `{ "c": number, "v": village id, "s": the village's integer seed, "g": "f"|"m", "k": scene of their workplace, "r": their
//! status, "b": their ties (`client::ties`) }`.
//! Nothing here is stored: the persona is a pure function of those few facts.

use serde_json::{json, Value};
use uuid::Uuid;

use super::ties::{self, Tie};
use crate::{hash::stable_hash, horizon::messages::Vec3};

/// What a lent NPC still does: talk, once spoken to. Nothing that would walk it away from the spot: only NPCs of their
/// own (notables, `client::settlers`) go with a player.
pub const LENT_ACTIONS: [&str; 2] = ["llm_turn", "dialogue"];

/// Whether the NPC named `name` only lends its body to citizens: the game knows them by this prefix
/// (`CrowdBorrowServer.PARLEUR_PREFIX`).
pub fn is_parleur(name: &str) -> bool {
    name.starts_with("Parleur")
}

/// What the game says of the citizen whose place the NPC's body has taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Lent {
    pub citizen: i64,
    pub village: String,
    pub seed: i64,
    pub female: bool,
    /// Scene file name (without extension) of their workplace, if any.
    pub workplace: Option<String>,
    /// What they are in ARES's order, when the game tells it (`CrowdStatus`).
    pub status: Option<Status>,
    /// Their day in the crowd's plan, when the game tells it.
    pub day: Option<Day>,
    /// The company they head, for the few who do.
    pub head: Option<Head>,
    /// Who holds an office of the village or heads a company there, as everybody in it knows.
    pub notables: Vec<Notable>,
    /// Their family, friends and rivals in the village.
    pub ties: Vec<Tie>,
    /// What is going on around them as they are lent; not a part of who they are ([`Lent::to_value`] leaves it out).
    pub around: Around,
}

/// Who heads one of the power's companies, or holds an office of their village (`universesimulator`, `heads` and
/// `officers` of a village).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// The corporation in `social`; the village's political entity for an `officer`.
    pub company: Uuid,
    pub name: String,
    pub title: String,
    /// Holds an office of the village, and heads no company.
    pub officer: bool,
}

/// Another citizen everybody in the village knows, by what they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notable {
    pub citizen: i64,
    pub female: bool,
    pub title: String,
    /// The company they head; empty for an office of the village.
    pub company: String,
    pub workplace: Option<String>,
}

impl Notable {
    /// `{ "c": number, "g": "f"|"m", "t": title, "n": company, "k": workplace }`.
    fn from_value(v: &Value) -> Option<Self> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(super::politics::plain).unwrap_or_default();
        let known = Self {
            citizen: v.get("c")?.as_i64()?,
            female: v.get("g").and_then(Value::as_str) == Some("f"),
            title: text("t"),
            company: text("n"),
            workplace: v.get("k").and_then(Value::as_str).filter(|k| !k.is_empty()).map(str::to_string),
        };
        (!known.title.is_empty() || !known.company.is_empty()).then_some(known)
    }

    fn to_value(&self) -> Value {
        let sex = if self.female { "f" } else { "m" };
        json!({ "c": self.citizen, "g": sex, "t": self.title, "n": self.company, "k": self.workplace })
    }
}

/// As many as are read of a village: more than any has.
const MAX_NOTABLES: usize = 12;

impl Head {
    /// As the narration's portraits name it.
    pub fn post(&self) -> super::portrait::Post {
        super::portrait::Post { title: self.title.clone(), at: self.name.clone(), heads: None }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Around {
    /// A guard is close enough to hear them.
    pub guard: bool,
    /// Which one: their number, and whether she is a woman.
    pub guard_is: Option<(i64, bool)>,
    /// An officer inspects the village today.
    pub inspection: bool,
    /// Refugees came by convoy these last days.
    pub convoy: bool,
    /// They came with it.
    pub newcomer: bool,
    /// The next one takes them away.
    pub leaving: bool,
    /// The village's work lacks goods.
    pub short: bool,
}

impl Around {
    /// What those a convoy brings or takes answer about it, with no model: it said another day than theirs.
    pub fn answers(self, citizen: i64) -> Vec<crate::dialogue::Dialogue> {
        const CAME_FR: [&str; 13] = [
            "viens d'arriver",
            "venez d'arriver",
            "tu arrives",
            "vous arrivez",
            "nouveau ici",
            "nouvelle ici",
            "d'où tu viens",
            "tu viens d'où",
            "d'où viens-tu",
            "d'où venez-vous",
            "vous venez d'où",
            "depuis longtemps",
            "depuis quand",
        ];
        const CAME_EN: [&str; 6] = [
            "just arrive",
            "just arrived",
            "new here",
            "where are you from",
            "where do you come from",
            "been here long",
        ];
        const CAME: [(&str, &str); 3] = [
            (
                "Oui, par le dernier convoi. Je ne connais presque personne ici, et on ne m'a pas dit pour combien de temps.",
                "Yes, with the last convoy. I hardly know anyone here, and nobody told me for how long.",
            ),
            (
                "Ça se voit ? Le convoi nous a laissés au dépôt, un sac chacun. Je cherche encore mes marques.",
                "Does it show? The convoy left us at the depot, one bag each. I'm still finding my feet.",
            ),
            (
                "Je viens d'Icare, comme tous ceux du convoi. Ici, tout est à réapprendre.",
                "I'm from Icare, like everyone in the convoy. Here, I have everything to learn again.",
            ),
        ];
        const GOES_FR: [&str; 7] =
            ["tu pars", "vous partez", "tu t'en vas", "tu vas où", "où tu vas", "où vas-tu", "où allez-vous"];
        const GOES_EN: [&str; 3] = ["are you leaving", "where are you going", "where do you go"];
        const GOES: [(&str, &str); 2] = [
            (
                "Je repars avec le convoi. Où, on ne nous l'a pas dit.",
                "I'm leaving with the convoy. Where to, they didn't say.",
            ),
            (
                "Mon nom est sur la liste du convoi. Je commençais tout juste à m'habituer.",
                "My name is on the convoy's list. I was only just getting used to this place.",
            ),
        ];
        let owned = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let (fr, en, lines): (&[&str], &[&str], &[(&str, &str)]) = match (self.newcomer, self.leaving) {
            (true, _) => (&CAME_FR, &CAME_EN, &CAME),
            (_, true) => (&GOES_FR, &GOES_EN, &GOES),
            _ => return Vec::new(),
        };
        let (say_fr, say_en) = lines[citizen.rem_euclid(lines.len() as i64) as usize];
        super::who::answer("who_convoy".into(), (owned(fr), say_fr.into()), (owned(en), say_en.into()))
            .into_iter()
            .collect()
    }

    fn told(self, status: Option<Status>, seed: i64) -> String {
        let of_the_order = matches!(status, Some(Status::Guard | Status::Executive));
        let mut out = String::new();
        if self.guard && !of_the_order {
            let name = self.guard_is.map(|(c, f)| format!(", {},", name_of(seed, c, f))).unwrap_or_default();
            out += &format!(
                " Un garde d'ARES{name} est tout près et peut t'entendre : tu parles bas, tu pèses tes mots, tu ne te \
                 plains de rien et tu ne dis rien contre ARES."
            );
        }
        if self.inspection {
            out += if of_the_order {
                " Un capo d'ARES Security inspecte le village aujourd'hui : tu veux que tout soit impeccable."
            } else {
                " Un capo d'ARES Security inspecte le village aujourd'hui : les patrouilles sont partout, le couvre-feu est \
                 avancé et tout le monde est nerveux."
            };
        }
        if self.newcomer {
            out +=
                " Tu es arrivé ces derniers jours, par le dernier convoi : tu découvres le village et tu n'y connais \
                    presque personne.";
        } else if self.leaving {
            out += " On t'a dit que tu repars avec le prochain convoi, d'ici un jour ou deux : tu ne sais pas où.";
        } else if self.convoy {
            out += " Un convoi de réfugiés d'Icare est arrivé au village ces derniers jours, et on en parle beaucoup.";
        }
        if self.short {
            out += match status {
                Some(Status::Itinerant | Status::Refugee) => {
                    " Le site manque de marchandises à travailler : moins de tâches, donc moins de paie, et tu comptes ce \
                     qui te reste pour ta couchette. Tu espères les prochaines livraisons."
                }
                Some(Status::Foreman) => {
                    " Le site manque de marchandises à travailler, mais tes quotas n'ont pas baissé : tu attends les \
                     prochaines livraisons."
                }
                Some(Status::Executive) => {
                    " Le site manque de marchandises : ARES en fait venir par convoi, au prix fort, et on te demande des \
                     comptes."
                }
                _ => {
                    " Le site manque de marchandises à travailler et tourne au ralenti ; toi, tu es payé à l'heure, mais \
                     tu crains que ça ne dure."
                }
            };
        }
        out
    }
}

/// A citizen's status in ARES's order, as the lore has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Itinerant,
    Refugee,
    Worker,
    Foreman,
    Guard,
    Executive,
}

impl Status {
    /// The game's name for each (`crowd_status.gd`).
    const NAMES: [(Self, &'static str); 6] = [
        (Self::Itinerant, "itinerant"),
        (Self::Refugee, "refugee"),
        (Self::Worker, "worker"),
        (Self::Foreman, "foreman"),
        (Self::Guard, "guard"),
        (Self::Executive, "executive"),
    ];

    fn from_name(name: &str) -> Option<Self> {
        Self::NAMES.iter().find(|(_, n)| *n == name).map(|(s, _)| *s)
    }

    fn name(self) -> &'static str {
        Self::NAMES.iter().find(|(s, _)| *s == self).map_or("", |(_, n)| n)
    }

    /// What they say they are, and what it makes them think: facts of the lore, no more.
    fn told(self, female: bool) -> (&'static str, &'static str) {
        match (self, female) {
            (Self::Itinerant, f) => (
                if f { "ambulante" } else { "ambulant" },
                "Tu es sans poste fixe : tu es payé à la tâche et ARES te mutera ailleurs d'ici un mois. Tu crains pour ta \
                 paie et tu rêves d'une place d'ouvrier.",
            ),
            (Self::Refugee, f) => (
                if f { "réfugiée d'Icare" } else { "réfugié d'Icare" },
                "Tu as fui la catastrophe d'Icare et tu es ici depuis peu, avec un contrat d'ARES. Tu es payé en coupons, \
                 et tu sens que certains t'en veulent d'être là.",
            ),
            (Self::Worker, f) => (
                if f { "ouvrière titulaire" } else { "ouvrier titulaire" },
                "Tu as un poste fixe et un salaire à l'heure, et tu as peur de perdre cette place. Tu évites les ennuis.",
            ),
            (Self::Foreman, _) => (
                "contremaître",
                "Tu réponds des quotas de tes brigades. Tu es un ancien ouvrier, et beaucoup te voient comme un traître : \
                 tu le sais.",
            ),
            (Self::Guard, f) => (
                if f { "patrouilleuse d'ARES Security" } else { "patrouilleur d'ARES Security" },
                "Tu gardes le village et tu contrôles les gens. Tu es sec, tu poses les questions et tu ne dis jamais de mal \
                 d'ARES.",
            ),
            (Self::Executive, _) => (
                "cadre d'ARES",
                "Tu as un beau logement et des produits importés, et tu tiens à ton rang. Tu défends ARES et tu restes \
                 poli, un peu distant.",
            ),
        }
    }
}

/// A citizen's day, as the crowd's plan has it (`CrowdPlan.profile`): places local to the village, hours of a day of 24.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    pub home: Vec3,
    pub work: Vec3,
    pub wake: f64,
    pub end: f64,
    pub sleep: f64,
    /// Added to all of it: those who work at night.
    pub lag: f64,
}

/// What a citizen is at, at some hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Work,
    Evening,
    Night,
}

impl Day {
    /// `hour` of a day of `rotation_h` hours.
    pub fn phase(&self, hour: f64, rotation_h: f64) -> Phase {
        let h = (hour * 24.0 / rotation_h.max(1.0) - self.lag).rem_euclid(24.0);
        match h {
            h if h < self.wake || h >= self.sleep => Phase::Night,
            h if h < self.end => Phase::Work,
            _ => Phase::Evening,
        }
    }

    /// `{ "h": home, "w": work, "t": [wake, end, sleep, lag] }`, in the `lent` property.
    fn from_lent(o: &serde_json::Map<String, Value>) -> Option<Self> {
        let at = |k: &str| {
            let v: Vec<f64> = serde_json::from_value(o.get(k)?.clone()).ok()?;
            (v.len() == 3 && v.iter().all(|x| x.is_finite())).then(|| Vec3 { x: v[0], y: v[1], z: v[2] })
        };
        let t: Vec<f64> = serde_json::from_value(o.get("t")?.clone()).ok()?;
        let [wake, end, sleep, lag] = t[..] else { return None };
        Some(Self { home: at("h")?, work: at("w")?, wake, end, sleep, lag })
    }
}

impl Lent {
    /// Reads the `lent` property; `None` when it is absent, cleared or malformed.
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        Some(Self {
            citizen: o.get("c")?.as_i64()?,
            village: o.get("v")?.as_str()?.to_string(),
            seed: o.get("s")?.as_i64()?,
            female: o.get("g").and_then(Value::as_str) == Some("f"),
            workplace: o.get("k").and_then(Value::as_str).filter(|k| !k.is_empty()).map(str::to_string),
            status: o.get("r").and_then(Value::as_str).and_then(Status::from_name),
            day: Day::from_lent(o),
            head: o.get("o").and_then(Head::from_value),
            notables: o
                .get("p")
                .and_then(Value::as_array)
                .map(|all| all.iter().take(MAX_NOTABLES).filter_map(Notable::from_value).collect())
                .unwrap_or_default(),
            ties: o
                .get("b")
                .and_then(Value::as_array)
                .map(|all| all.iter().take(ties::MAX_TIES).filter_map(Tie::from_value).collect())
                .unwrap_or_default(),
            around: Around {
                guard: o.get("q").and_then(Value::as_bool).unwrap_or(false),
                guard_is: o.get("u").and_then(|u| Some((u.get("c")?.as_i64()?, u.get("g")?.as_str()? == "f"))),
                inspection: o.get("i").and_then(Value::as_bool).unwrap_or(false),
                convoy: o.get("y").and_then(Value::as_bool).unwrap_or(false),
                newcomer: o.get("a").and_then(Value::as_bool).unwrap_or(false),
                leaving: o.get("z").and_then(Value::as_bool).unwrap_or(false),
                short: o.get("l").and_then(Value::as_bool).unwrap_or(false),
            },
        })
    }

    /// As [`from_value`](Self::from_value) reads it, without what is around them.
    pub fn to_value(&self) -> Value {
        let sex = if self.female { "f" } else { "m" };
        let mut v = json!({ "c": self.citizen, "v": self.village, "s": self.seed, "g": sex, "k": self.workplace });
        if let Some(s) = self.status {
            v["r"] = json!(s.name());
        }
        if let Some(d) = &self.day {
            v["h"] = json!([d.home.x, d.home.y, d.home.z]);
            v["w"] = json!([d.work.x, d.work.y, d.work.z]);
            v["t"] = json!([d.wake, d.end, d.sleep, d.lag]);
        }
        if let Some(h) = &self.head {
            v["o"] = json!({ "id": h.company, "n": h.name, "t": h.title });
            if h.officer {
                v["o"]["f"] = json!(true);
            }
        }
        if !self.notables.is_empty() {
            v["p"] = self.notables.iter().map(Notable::to_value).collect();
        }
        if !self.ties.is_empty() {
            v["b"] = self.ties.iter().map(Tie::to_value).collect();
        }
        v
    }
}

impl Head {
    fn from_value(v: &Value) -> Option<Self> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(super::politics::plain).unwrap_or_default();
        let officer = v.get("f").and_then(Value::as_bool).unwrap_or(false);
        let head = Self { company: v.get("id")?.as_str()?.parse().ok()?, name: text("n"), title: text("t"), officer };
        (!head.name.is_empty() && !(officer && head.title.is_empty())).then_some(head)
    }

    /// Who they are, in place of a job and a status.
    fn told(&self) -> String {
        if self.officer {
            return format!(
                "Tu occupes le poste de {title} à {name}, sous les ordres du directeur de site. Tu connais les règles et les \
                 registres du site, tu tiens à ta place, tu restes poli et précis, et tu renvoies au directeur ce qui le \
                 regarde.",
                title = self.title,
                name = self.name,
            );
        }
        let title = if self.title.is_empty() { "dirigeant" } else { &self.title };
        format!(
            "Tu es {title} d'{name} : tu diriges cette entreprise d'ARES et tu sièges au conseil planétaire. Tu es dans ce \
             village pour voir par toi-même comment on y travaille. Tu as l'habitude qu'on t'obéisse ; tu restes courtois \
             et bref, tu défends ARES, et tu ne livres aucun secret de l'entreprise.",
            name = self.name,
        )
    }
}

/// The person a lent citizen is.
#[derive(Debug, Clone, PartialEq)]
pub struct Citizen {
    pub name: String,
    /// The persona the model plays (French, as the others).
    pub persona: String,
}

const FEMALE: [&str; 24] = [
    "Aïcha", "Maria", "Lena", "Priya", "Yuki", "Amara", "Sofia", "Nadia", "Ingrid", "Chen", "Fatou", "Elena", "Mei",
    "Zoé", "Ruth", "Camila", "Anya", "Leila", "Hana", "Ines", "Tamar", "Noor", "Greta", "Ximena",
];
const MALE: [&str; 24] = [
    "Karim", "Tomás", "Jonas", "Ravi", "Kenji", "Moussa", "Luca", "Omar", "Bjorn", "Wei", "Idris", "Mateo", "Hiro",
    "Yann", "Samuel", "Diego", "Ivan", "Tariq", "Jin", "Noé", "Ezra", "Amir", "Lars", "Emeka",
];
const FAMILY: [&str; 24] = [
    "Okafor", "Silva", "Novak", "Sharma", "Tanaka", "Diallo", "Rossi", "Haddad", "Larsen", "Zhou", "Traoré", "Moreno",
    "Sato", "Dupont", "Cohen", "Reyes", "Volkov", "Nasser", "Park", "Lemaire", "Mizrahi", "Ahmadi", "Berg", "Mbeki",
];

/// How a workplace is told in a persona. Only what the game really has.
fn job_of(workplace: Option<&str>) -> &'static str {
    match workplace {
        Some("cargo_depot") => "travailles au dépôt de marchandises du village",
        Some("garage") => "travailles au garage du village",
        Some("mine_portal" | "mine_site" | "mine_administration" | "mine_maintenance") => "travailles à la mine",
        Some("changing_rooms") => "travailles aux vestiaires de la mine",
        Some("guard_post" | "security_fire_station") => "es de garde au poste de sécurité du village",
        Some("infirmary") => "soignes les gens à l'infirmerie du village",
        Some("canteen") => "sers les repas à la cantine du village",
        Some("bar") => "sers au bar du village",
        Some("retail_shop") => "vends au magasin du village",
        Some("school") => "gardes les enfants à l'école du village",
        Some("municipal_services") => "travailles aux services du village",
        Some("town_hall") => "tiens les registres à la mairie du village",
        Some("geology_department") => "suis les plans d'extraction au bureau de géologie",
        _ => "as un travail ordinaire au village",
    }
}

/// One draw of a citizen among `n`, the same on every machine and every build ([`stable_hash`]), one per salt. The high
/// bits: FNV-1a's low bits barely move between close inputs (citizens 17 and 18).
fn draw(seed: i64, citizen: i64, salt: &str, n: usize) -> usize {
    ((stable_hash(&["citizen", &seed.to_string(), &citizen.to_string(), salt]) >> 32) % n as u64) as usize
}

/// The citizen's own id, whichever body stands for them: their notes and their talks are kept under it.
pub fn citizen_id(lent: &Lent) -> Uuid {
    id_of(&lent.village, lent.citizen)
}

/// The same for any citizen of a village.
pub fn id_of(village: &str, citizen: i64) -> Uuid {
    let part = |salt| stable_hash(&["citizen-id", village, &citizen.to_string(), salt]);
    Uuid::from_u64_pair(part("high"), part("low"))
}

const TEMPERS: [(&str, &str); 6] = [
    ("discret", "Tu parles peu et tu pèses tes mots."),
    ("bavard", "Tu aimes bavarder et tu digresses volontiers."),
    ("méfiant", "Tu te méfies des inconnus et tu poses des questions avant de répondre."),
    ("jovial", "Tu es de bonne humeur et tu plaisantes facilement."),
    ("fatigué", "Tu es fatigué par ta journée et tu réponds sans détour."),
    ("curieux", "Tu es curieux des nouveaux venus et tu les questionnes."),
];

/// Their name. The game draws the same one (`citizen_name.gd`): the lists, their order and the draw go together.
pub fn citizen_name(lent: &Lent) -> String {
    name_of(lent.seed, lent.citizen, lent.female)
}

/// The name of any citizen of the village drawn from `seed`.
pub fn name_of(seed: i64, citizen: i64, female: bool) -> String {
    let given = if female { FEMALE } else { MALE };
    format!(
        "{} {}",
        given[draw(seed, citizen, "first", given.len())],
        FAMILY[draw(seed, citizen, "family", FAMILY.len())]
    )
}

/// What of the lore they know (`llm::lore`, tags): what is told in the village, and what their work teaches.
pub fn knowledge_of(lent: &Lent) -> Vec<String> {
    let rank = match lent.status {
        Some(Status::Guard) => "ares_security",
        Some(Status::Executive) => "village_direction",
        _ => "",
    };
    let work = match lent.workplace.as_deref() {
        Some("cargo_depot") => "depot",
        Some("garage") => "garage",
        Some(w) if w.starts_with("mine_") || w == "changing_rooms" => "mine",
        _ => "",
    };
    ["tarsis_3", "village", work, rank].into_iter().filter(|t| !t.is_empty()).map(String::from).collect()
}

/// What a character (`client::settlers::characters`) is besides: known in the village, and hoping for more, within what
/// ARES lets their status hope for.
pub fn standing_of(lent: &Lent) -> String {
    let hope = match lent.status {
        Some(Status::Itinerant) => "ta mutation a été repoussée, et tu fais tout pour obtenir un poste fixe",
        Some(Status::Refugee) => "tu veux sortir de ton contrat et avoir enfin une vraie place ici",
        Some(Status::Worker) => "tu vises une place de contremaître",
        Some(Status::Foreman) => "tu voudrais que les gens de tes brigades te respectent, pas seulement les chefs",
        Some(Status::Guard) => "tu voudrais commander le poste un jour",
        Some(Status::Executive) => "tu voudrais qu'on te confie un site plus important",
        None => "tu voudrais une vie meilleure",
    };
    format!(" Beaucoup de gens te connaissent et viennent te parler. En ce moment, {hope}.")
}

/// Who the lent citizen is: a name, a temper, a job, and what they know and do not.
pub fn citizen(lent: &Lent) -> Citizen {
    let name = citizen_name(lent);
    let (temper, line) = TEMPERS[draw(lent.seed, lent.citizen, "temper", TEMPERS.len())];
    let does = match (&lent.head, lent.status.map(|s| s.told(lent.female))) {
        (Some(head), _) => head.told(),
        (None, Some((what, thinks))) => format!("Tu {} ; tu es {what}. {thinks}", job_of(lent.workplace.as_deref())),
        (None, None) => format!(
            "Tu {} ; tu n'es ni un chef ni un personnage important, juste quelqu'un qui vit ici.",
            job_of(lent.workplace.as_deref())
        ),
    };
    let persona = format!(
        "Tu es {name}, {} du village. Tu es {temper}. {line} {gender} {does}{tied}{around} Tu ne sais rien de ce qui se passe loin du village et tu ne promets rien que tu ne \
         puisses tenir. Tu réponds en une ou deux phrases courtes.",
        match (&lent.head, lent.female) {
            (Some(h), _) if !h.officer => "de passage loin de la capitale, dans une maison",
            (_, true) => "habitante",
            (_, false) => "habitant",
        },
        gender = if lent.female {
            "Tu es une femme : tu parles de toi au féminin."
        } else {
            "Tu es un homme : tu parles de toi au masculin."
        },
        tied = ties::told_of(lent),
        around = lent.around.told(lent.status, lent.seed),
    );
    Citizen { name, persona }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lent(c: i64) -> Lent {
        Lent {
            citizen: c,
            village: "v".into(),
            seed: 4242,
            female: false,
            workplace: Some("garage".into()),
            status: None,
            day: None,
            head: None,
            notables: Vec::new(),
            ties: Vec::new(),
            around: Around::default(),
        }
    }

    #[test]
    fn the_head_of_a_company_is_one_and_is_kept_as_one() {
        let v = json!({ "c": 1, "v": "v", "s": 2, "r": "executive",
            "o": { "id": Uuid::from_u128(7), "n": "ARES Mining", "t": "Généralissime" } });
        let lent = Lent::from_value(&v).unwrap();
        assert!(citizen(&lent).persona.contains("Tu es Généralissime d'ARES Mining"));
        assert_eq!(Lent::from_value(&lent.to_value()), Some(lent), "kept");
        let nameless = json!({ "c": 1, "v": "v", "s": 2, "o": { "id": "x", "n": "ARES Mining" } });
        assert_eq!(Lent::from_value(&nameless).unwrap().head, None);
    }

    #[test]
    fn what_goes_on_around_them_is_said_and_not_kept() {
        let v = json!({ "c": 1, "v": "v", "s": 2, "r": "itinerant", "q": true, "i": true, "y": true });
        let near = Lent::from_value(&v).unwrap();
        let persona = citizen(&near).persona;
        assert!(["tout près", "inspecte", "convoi"].iter().all(|w| persona.contains(w)), "{persona}");
        let kept = Lent::from_value(&near.to_value()).unwrap();
        assert_eq!(kept.around, Around::default());
        assert!(!citizen(&kept).persona.contains("tout près"));
        let guard = Lent { status: Some(Status::Guard), ..near };
        assert!(!citizen(&guard).persona.contains("tout près"), "a guard fears no guard");
    }

    #[test]
    fn the_same_citizen_is_the_same_person() {
        assert_eq!(citizen(&lent(17)), citizen(&lent(17)));
    }

    #[test]
    fn the_names_are_those_the_game_draws() {
        // The game draws them too, to show the name once given (DyingStar, citizen_name.gd and test_acquaintances.gd).
        let name = |seed, citizen, female| citizen_name(&Lent { citizen, seed, female, ..lent(0) });
        assert_eq!(name(4242, 17, false), "Luca Moreno");
        assert_eq!(name(4242, 17, true), "Sofia Moreno");
        assert_eq!(name(-7, 1976, true), "Anya Haddad");
        assert_eq!(name(918273645, 14799, false), "Idris Volkov");
    }

    #[test]
    fn a_citizen_has_an_id_of_their_own_and_reads_back_as_written() {
        assert_eq!(citizen_id(&lent(17)), citizen_id(&Lent { workplace: None, ..lent(17) }));
        assert_ne!(citizen_id(&lent(17)), citizen_id(&lent(18)));
        assert_ne!(citizen_id(&lent(17)), citizen_id(&Lent { village: "w".into(), ..lent(17) }));
        assert_eq!(Lent::from_value(&lent(17).to_value()), Some(lent(17)));
        let idle = Lent { workplace: None, female: true, ..lent(3) };
        assert_eq!(Lent::from_value(&idle.to_value()), Some(idle));
    }

    #[test]
    fn a_citizens_day_is_that_of_the_crowd() {
        let v = json!({ "c": 1, "v": "v", "s": 2, "h": [1, 0, 2], "w": [30.5, 0, 4], "t": [6.5, 17.0, 22.0, 0] });
        let lent = Lent::from_value(&v).unwrap();
        let day = lent.day.unwrap();
        assert_eq!((day.work.x, day.wake), (30.5, 6.5));
        assert_eq!(Lent::from_value(&lent.to_value()), Some(lent), "kept whole");
        let at = |hour| day.phase(hour, 24.0);
        assert_eq!([at(3.0), at(7.0), at(18.0), at(23.0)], [Phase::Night, Phase::Work, Phase::Evening, Phase::Night]);
        assert_eq!(day.phase(24.5, 25.0), Phase::Night, "a longer day");
        assert_eq!(Day { lag: 12.0, ..day }.phase(23.0, 24.0), Phase::Work, "works at night");
        let broken = json!({ "c": 1, "v": "v", "s": 2, "h": [1, 0], "w": [3, 0, 4], "t": [6, 17, 22, 0] });
        assert_eq!(Lent::from_value(&broken).unwrap().day, None);
    }

    #[test]
    fn a_citizen_knows_the_village_and_their_work() {
        let of = |k: Option<&str>, status| knowledge_of(&Lent { workplace: k.map(Into::into), status, ..lent(1) });
        assert_eq!(of(Some("garage"), None), ["tarsis_3", "village", "garage"]);
        assert_eq!(of(Some("mine_portal"), None)[2], "mine");
        assert_eq!(of(None, None).len(), 2);
        assert_eq!(of(Some("guard_post"), Some(Status::Guard))[2], "ares_security");
    }

    #[test]
    fn an_officer_of_the_village_is_of_the_village_and_kept_as_one() {
        let v = json!({ "c": 1, "v": "v", "s": 2, "r": "executive", "l": true,
            "o": { "id": Uuid::from_u128(9), "n": "M0001", "t": "Greffier", "f": true } });
        let l = Lent::from_value(&v).unwrap();
        assert!(l.head.as_ref().unwrap().officer && l.around.short);
        assert_eq!(Lent::from_value(&l.to_value()).unwrap().head, l.head);
        let persona = citizen(&l).persona;
        assert!(persona.contains("Greffier à M0001") && persona.contains("habitant du village"), "{persona}");
        assert!(persona.contains("au prix fort"), "{persona}");
    }

    #[test]
    fn a_status_is_told_by_the_game_and_shapes_the_persona() {
        for (status, name) in Status::NAMES {
            let l = Lent { status: Some(status), female: true, ..lent(3) };
            assert_eq!(l.to_value()["r"], name);
            assert_eq!(Lent::from_value(&l.to_value()).unwrap(), l);
            assert!(citizen(&l).persona.contains(status.told(true).0));
        }
        assert_eq!(Lent::from_value(&json!({ "c": 1, "v": "a", "s": 2, "r": "king" })).unwrap().status, None);
    }

    #[test]
    fn citizens_are_told_apart() {
        let names: std::collections::HashSet<String> = (0..200).map(|c| citizen(&lent(c)).name).collect();
        assert!(names.len() > 100, "{} names for 200 citizens", names.len());
    }

    #[test]
    fn another_village_gives_another_person() {
        let other = Lent { seed: 7, ..lent(17) };
        assert_ne!(citizen(&lent(17)), citizen(&other));
    }

    #[test]
    fn a_parleur_is_known_by_its_name() {
        assert!(is_parleur("Parleur A"));
        assert!(!is_parleur("Karl Weber"));
    }

    #[test]
    fn the_persona_holds_the_name_the_job_and_the_gender() {
        let f = citizen(&Lent { female: true, workplace: Some("mine_site".into()), ..lent(3) });
        assert!(f.persona.contains(&f.name));
        assert!(f.persona.contains("habitante") && f.persona.contains("au féminin"));
        assert!(f.persona.contains("la mine"));
        assert!(citizen(&lent(3)).persona.contains("garage"));
        assert!(citizen(&Lent { workplace: None, ..lent(3) }).persona.contains("ordinaire"));
    }

    #[test]
    fn the_property_is_read_or_refused() {
        let ok = Lent::from_value(&json!({ "c": 5, "v": "abc", "s": 99, "g": "f", "k": "cargo_depot" })).unwrap();
        assert_eq!((ok.citizen, ok.village.as_str(), ok.seed, ok.female), (5, "abc", 99, true));
        assert_eq!(ok.workplace.as_deref(), Some("cargo_depot"));
        assert!(Lent::from_value(&json!({ "c": 5 })).is_none());
        assert!(Lent::from_value(&json!(null)).is_none());
        assert!(Lent::from_value(&json!("")).is_none());
        assert_eq!(Lent::from_value(&json!({ "c": 1, "v": "a", "s": 2, "k": "" })).unwrap().workplace, None);
    }

    #[test]
    fn who_came_by_convoy_says_so_without_the_model() {
        use crate::dialogue::{Dialogues, Line, Outcome};
        let said = |a: Around, text: &str, lang| match Dialogues::new(a.answers(5972)).heard_in(
            "p",
            text,
            lang,
            std::time::Instant::now(),
            &Default::default(),
        ) {
            Outcome::Reply { line: Line::Exact(s), .. } => Some(s),
            _ => None,
        };
        let came = Around { newcomer: true, ..Default::default() };
        assert!(said(came, "Bonjour ! Tu viens d'arriver ?", None).unwrap().contains("convoi"));
        assert!(said(came, "Where are you from?", Some("en")).unwrap().contains("convoy"));
        assert!(said(Around { leaving: true, ..Default::default() }, "Tu pars ?", None).is_some());
        assert_eq!(said(Around::default(), "Tu viens d'arriver ?", None), None);
    }
}
