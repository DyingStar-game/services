# Cerveau des PNJ : utilité + HTN/GOAP, déclaré en données (conception)

Statut : **étapes 1 à 7 faites** (2026-11-28). Remplace, à terme, le GOAP-lite de `planning/` et
l'arbitrage par priorités du registre d'actions. Lot F de
`NPC_ROADMAP_COMPORTEMENTS.md`, cadré par les choix du 2026-11-28 :

- cibles : **besoins et motivations**, **métiers en chaînes**, **vie sociale entre PNJ** ;
- auteurs : comportements **déclarés en données** (YAML, plus tard le Studio), le Rust
  ne fournit que des primitives ;
- moteur : **utilité** pour choisir le but, **HTN** pour le décomposer, **GOAP** pour
  l'imprévu ;
- échelle : **des centaines de PNJ par client**.

Le module vit dans `src/mind/`, pur (sans Horizon ni base), et tourne dans le client
(tous les clients PNJ, celui du cluster compris). Le LLM reste au dialogue.

## 1. Les quatre étages

Les exemples ci-dessous parlent de faim et de cantine pour illustrer le moteur ; les esprits
livrés (`config/minds/`) n'ont que ce que le jeu a (le besoin `social`, le travail au
dépôt). Un besoin s'ajoute en YAML, sans code, quand le jeu le permet.

```
 capteurs (Rust)          faits : need.hunger, shift, at.canteen, role, nearby.npc…
      │
 1. besoins               dérivent avec l'heure planétaire, changent par les effets
      │
 2. utilité               chaque but a un score = produit de considérations (courbes)
      │                   le meilleur gagne, avec hystérésis (on ne papillonne pas)
 3. HTN (+ GOAP)          le but devient une liste de tâches primitives :
      │                   méthodes ordonnées (première applicable), `achieve:` délègue
      │                   au GOAP sur les effets déclarés des opérateurs
 4. exécution             une primitive à la fois (walk_to, wait, interact, chat…),
                          effets appliqués à la réussite, replanification à l'échec,
                          interruption par un but plus urgent
```

## 2. Format (exemple réduit)

```yaml
format_version: 1
needs:                                  # 0..100, dérive par heure planétaire
  hunger:     { start: 30, per_hour: 5 }
  fatigue:  { start: 20, per_hour: 3 }
  social:   { start: 50, per_hour: -4 } # 100 = comblé
traits: { sociable: 0.6, assidu: 0.8 }  # 0..1, surchargeables par PNJ

goals:                                  # choisi par l'utilité
  work:
    consider:
      - { input: shift.work, curve: bool }
      - { input: trait.assidu, curve: linear }
    task: work
  eat:
    consider:
      - { input: need.hunger, curve: { logistic: { mid: 60, steep: 0.15 } } }
    task: have_a_meal
  chat:
    consider:
      - { input: need.social, curve: { inverse: { from: 0, to: 100 } } }
      - { input: nearby.npc, curve: bool }
      - { input: trait.sociable, curve: linear }
    task: chat
  wander: { weight: 0.15, task: wander }   # toujours un peu tentant : repli

tasks:                                  # HTN : méthodes essayées dans l'ordre
  have_a_meal:
    - when: [at.canteen]
      do: [eat_on_site]
    - do: [{ walk_to: canteen }, eat_on_site]
  chat:
    - do: [{ meet: someone }, { chat: 60 }]

operators:                              # primitives, avec leurs effets
  eat_on_site:
    primitive: { wait: 600 }
    requires: [at.canteen]
    effects: { need.hunger: -70 }
```

Les entrées (`input`) : `need.<nom>`, `trait.<nom>`, `shift.<activité>` (emploi du
temps), `at.<lieu>`, `role.<rôle>`, `nearby.npc`, `nearby.player`, `hour` (0..1),
`alarm.on`, `alarm.warning`, `alarm.during` (sirène de tempête du village ; aussi pour les conditions des dialogues). Une
considération rend un nombre dans 0..1 ; le score d'un but est le produit de ses
considérations (compensé pour ne pas punir les buts qui en ont beaucoup) fois `weight`.

## 3. Règles

- **Déterministe et testable** : à faits égaux, mêmes choix ; le hasard passe par le
  générateur de l'`ActionContext`.
- **Validation au chargement** : primitive inconnue, tâche inconnue, cycle HTN, entrée
  inconnue, but sans tâche → refus avec un message clair (comme `npc-client check`).
- **Coûts maîtrisés** : utilité réévaluée chaque seconde, plan recalculé seulement au
  changement de but ou à l'échec ; GOAP borné (nombre de nœuds) ; état de planification
  compact (faits internés en entiers).
- **Hystérésis** : un but en cours garde la main tant qu'un autre ne le dépasse pas
  d'une marge, sauf but marqué `urgent`.
- **Social** : dans un client, un tableau de rendez-vous partagé apparie deux PNJ qui
  veulent bavarder (aucune donnée par la gateway) ; entre clients différents, seulement
  ce que la perception montre.
- **Migration** : un PNJ passe au nouveau cerveau par un champ `mind:` (définition ou
  gabarit de rôle). Les actions existantes deviennent des primitives (`action: <nom>`)
  le temps d'être découpées.

## 3 bis A. La sirène de tempête passe avant l'esprit (`client/shelter.rs`, fait le 2026-12-26)

Quand la sirène du village sonne, le PNJ lâche ce qu'il fait, esprit ou profil d'actions, et va au plus proche de son
domicile et de son lieu de travail. Il y reste jusqu'à la fin de l'alerte (statut `sheltering`), puis ressort dans la
minute, chacun à son moment, et son esprit choisit un nouveau but.

- **Les PNJ d'entrepôt aussi** arrêtent leur travail (décision de l'utilisateur, 2026-12-26), une fois leur caisse posée.
- **Avant de partir** : en conversation, il prévient le joueur (une fois par alerte) et attend 3 s ; à l'abri, il répond
  encore. Une caisse en main est d'abord posée (60 s au plus). À bord d'un véhicule, il reste dans la cabine.
- **Passent avant** : la modération, une tâche donnée à la main, un corps prêté à un citoyen (il prévient, sans bouger).
- **Pendant l'abri, l'esprit et ses règles ne tournent pas** : `alarm.*` y sert surtout aux dialogues, et aux PNJ qui
  n'ont pas pu s'abriter (à bord, sans abri connu).
- Il marche à 2 m/s : le jeu ne fait pas encore courir les PNJ.

## 3 ter. Règles « quand… alors… » (`mind/rules.rs`, fait le 2026-11-29)

Un réflexe qu'un auteur ajoute à un esprit sans écrire de but : **quand** quelque chose
arrive, **si** la situation s'y prête, **alors** un effet. Écrites dans l'esprit
(`rules:`), vérifiées à la lecture contre ses buts et ses dialogues.

```yaml
rules:
  accueillir:
    about: saluer les joueurs qui arrivent
    on: { meets: player }            # hears: [mots] | meets: player|npc | becomes: "condition"
    when: ["!shift.work"]            # conditions en plus (celles des dialogues)
    then:
      - say: "Bienvenue au village !"
      - dialogue: accueil            # un dialogue de l'esprit, ouvert pour la personne
      - want: { goal: wander, strength: 0.6, for: 3600 }
      - set: { has.a_vu_un_joueur: true }
    cooldown: 300                    # secondes, par personne
```

- Déclencheurs : un joueur proche (12 m) dit des mots (règles des dialogues, pluriel
  compris) ; un joueur ou un PNJ arrive près ; une condition **devient** vraie (une fois,
  pas tant qu'elle le reste).
- Les règles **poussent l'esprit, elles ne le commandent pas** : `want` donne une envie
  que l'esprit pèse avec le reste ; un but vaut au moins l'envie qu'on en a
  (`want.<but>`, comme une promesse) ; l'envie s'éteint à son terme ou une fois le but
  atteint. `set` pose des faits `has.*` que buts, tâches et dialogues lisent.
- Studio : onglet **Règles** (Quand → Si → Alors) ; le banc d'essai prend un événement
  (un joueur arrive, un joueur dit…) et montre les règles déclenchées et leur effet sur
  le choix (`mind::bench::run_with`).

## 3 bis. Le modèle propose, l'esprit décide

Le LLM donne la touche réaliste, l'esprit garde la cohérence :

- **Le modèle voit l'esprit** : ce qu'il ressent (`high` / `low` des besoins : « tu as
  faim », « tu te sens seul »), ce qu'il fait (`about` du but en cours), son service,
  ses promesses en cours, et ce qu'il peut promettre.
- **Il peut promettre** (outil `promise`, à mettre dans `llm.tools`) l'un des buts
  marqués `promise: true`, envers le joueur qui lui parle, avec un lieu connu s'il le
  faut. Une promesse devient une entrée `want.<but>` (force 0,8, une heure) que
  l'utilité pèse comme le reste : un PNJ affamé mange d'abord, puis tient parole.
- **Le temps** : le jeu est en temps réel, l'heure de référence est l'UTC. Le joueur peut fixer un
  délai (« dans dix minutes », « reviens dans trois jours ») : le modèle le met dans `in_minutes` et/ou
  `in_days` (au plus 30 jours), le code calcule `not_before` (secondes Unix UTC). Avant cette date la
  promesse ne tire pas (`want.<but>` absent) et le modèle la voit avec son délai (« dans 3 jours ») ;
  elle vit six heures après sa date (un client éteint à l'heure dite la tient encore au retour), puis est lâchée. Elle est gardée avec le reste de l'esprit, donc
  survit à un redémarrage du client. Mesuré (`qwen3-4b`, famille `time` du banc) : 5/5.
- Les étapes du but promis trouvent le lieu et la personne par `walk_to: promised` et
  `meet: promised`. Tenue, la promesse disparaît et le PNJ s'en souvient (« tu as tenu
  ta promesse ») pour ses conversations suivantes.
- Un PNJ qui a un esprit ne fait, par le modèle, que parler, retenir et promettre : il
  ne se déplace que par son esprit.

```yaml
needs:
  hunger: { start: 25, per_hour: 4, high: tu as faim }
goals:
  join:
    about: retrouver plus tard la personne qui te parle, pour discuter
    promise: true
    consider: [{ input: want.join, curve: linear }]
    task: join
tasks:
  join:
    - do: [{ meet: promised }, talk]
```

## 4. Phasage

| # | Étape | État |
|---|---|---|
| 1 | Modèle, chargement et validation du YAML (`mind/model.rs`) | fait, testé |
| 2 | Besoins, utilité : courbes, score compensé, hystérésis, buts au repos (`needs.rs`, `utility.rs`) | fait, testé |
| 3 | HTN + GOAP borné, prérequis non écrits trouvés seuls (`plan.rs`, propriété « tout plan se rejoue ») | fait, testé |
| 4 | Agent et primitives en jeu : `walk_to`, `wait`, `stroll`, `meet`, `chat`, `action`, `routine` (`agent.rs`, `exec.rs`) | fait, essai réel |
| 5 | Client : `mind:` d'une définition, esprit du rôle (`config/minds/villager.yaml`, `storekeeper.yaml`) | fait, essai réel |
| 6 | Vie sociale : rencontre du PNJ le plus proche, bavardage scripté | premier niveau, essai réel |
| 7 | Besoins gardés dans le SQLite du client | fait, essai réel |
| 8 | Pont modèle → esprit : ressentis, promesses (`mind/promise.rs`, outil `promise`) | fait, testé (un essai réel demande un joueur) |
| 9 | Promesses gardées dans le SQLite du client, outil `renounce` | fait, testé |
| 10 | Bavardage à deux : invitation, le partenaire s'arrête et répond (`mind/social.rs`, `invited`, `meet: inviter`) | fait, essai réel |
| 10 bis | Bavardage entre clients différents : l'invitation est un acte (`npc_invite`, PNJ en vue, à 40 m), la gateway la remet au client de l'autre (`invited`), sans rien garder | fait, essai réel |
| 14 | Règles « quand… alors… » (déclencheur, conditions, effets : dire, ouvrir un dialogue, envie, faits), éditées dans le studio et essayées au banc ; tout but vaut au moins l'envie qu'on en a | fait, vérifié en jeu |
| 13 | Voix des PNJ de rôle (client du cluster) : villageois et magasiniers ont `llm_turn` (persona par rôle, `config/roles.yaml`) ; quand l'esprit va bavarder, le modèle ouvre la conversation (`chat:open`, 8 s, sinon une réplique écrite) | fait, vérifié en jeu |
| 12 | Services du jeu : savoir pour parler (corporations, amis, demandes d'amitié, argent, biens) et relations (amis préférés pour bavarder, demandes acceptées selon le caractère, outil `befriend`), par le relais de la gateway (`gateway/services.rs`, `mind/knowledge.rs`) | fait ; en jeu, attend les audiences de `npc-login` dans Keycloak |
| 11 | Personnalité : traits tirés par PNJ dans des fourchettes (déterministe, d'après son id), surchargeables par sa définition, dits au modèle (« Ton caractère : … ») | fait, testé |

## 4 bis. Affinité par joueur (13 décembre 2026)

Chaque PNJ garde un score de -100 à +100 par joueur (`src/mind/affinity.rs`, table `affinity` du client, effacé avec
le joueur par `forget_player`, visible dans l'onglet « Relations » de la page du PNJ dans le studio). **Le temps limite
ce qu'un joueur peut obtenir** : le score monte lentement et chute vite.

- Parler rapporte +1 par échange jusqu'à 15 ; un geste aimable +4 (intention `kind` de l'interprète) ; une
  promesse tenue +10 ; une insulte ou une menace -8 (`rude`, jamais ralentie).
- **Au plus 10 points gagnés sur toute fenêtre glissante de 24 h** avec un même PNJ : une longue conversation ne vaut pas plus, et minuit ne remet rien à zéro.
- **Un seul palier par jour** : paliers à 20, 40, 60 et 80 ; quand le score atteint le seuil d'un palier moins
  d'un jour après le précédent franchi, il attend à seuil - 1.
- Conséquence : devenir ami (20) prend au moins 2 jours, et se faire proposer l'amitié (60) au moins 6.

- **Première impression** (une fois par joueur, hors plafond du jour) : à la première phrase, le PNJ lit le profil du
  joueur dans Social (`GET /api/profiles/{id}`, déjà ouvert aux PNJ) : une réputation négative le rend méfiant
  (jusqu'à -30), une bonne ou un standing élevé le réchauffe à peine (au plus +10, sous tous les paliers).

Le modèle sait ce qu'il ressent (« tu te méfies de lui », « tu l'apprécies beaucoup »).

| Ce que ça commande | Seuil (réglable dans `llm`) |
|---|---|
| Accepter l'amitié (outil `befriend`) | `befriend_min_affinity` 20 (donc 2 jours au moins) et `befriend_min_talks` 5 échanges |
| Proposer lui-même son amitié, sans demande | `befriend_offer_affinity` 60 |
| Don d'argent (`pay`) | être ami **et** `pay_min_affinity` 50 |

Limites : l'affinité ne vient que de ce qui est dit (le ton est jugé par le modèle, donc manipulable : une
flatterie répétée suffit à monter) et des promesses tenues ; la réputation et le standing de Social ne
servent qu'à la première impression. Les échanges comptés pour `befriend_min_talks` sont gardés avec le score.

## 4 ter. Rumeurs entre personnages d'un même village (13 décembre 2026)

`src/mind/rumor.rs`, sans modèle, dans un même client (rien ne voyage entre clients). Quand un PNJ voit un joueur
être aimable (`kind`), agressif (`rude`), se faire un ami ou recevoir un don, il le raconte au village : les
autres PNJ **du même village** (celui qui contient le PNJ, d'après les données du monde ; sans village connu, pas
de rumeur) l'apprennent **120 s plus tard** par un proche (`client::ties`, dit : « ta sœur Mei t'a dit »), 20 min plus tard par n'importe qui, une fois chacun, deux au plus par tour, et l'oublient après 6 h. Un
ouï-dire déplace l'affinité de moins d'un tiers de ce que ferait le fait vu (+1 aimable, -2 agressif, +2 ami ou
don, sous le plafond quotidien) et arrive au modèle comme « Ouï-dire : on raconte au village que… (une rumeur, pas
un fait : ne l'affirme pas) ». Le PNJ qui a vu la scène ne la réentend pas ; une rumeur plus récente du même
fait par le même PNJ remplace la précédente ; 100 rumeurs au plus.

Pas fait : la déformation d'une rumeur de bouche en bouche.

## 4 quater. Liens et journal du village (27 décembre 2026)

- **Liens** (`src/client/ties.rs`) : famille, ami, rival. Pour un citoyen de la foule, le jeu les tire de la graine du
  village (`crowd_ties.gd`), réciproques, et les dit dans `lent.b` ; pour un personnage, la narration les écrit (`ties`
  de sa fiche, « Ses liens » au studio). Ils entrent dans sa personnalité, répondent sans modèle (« tu as de la
  famille ? », « tu connais Mei ? ») et portent les rumeurs.
- **Journal** (`src/client/journal.rs`, table `journal`) : ce qui est vraiment arrivé au village depuis 5 jours. Convoi de
  réfugiés et inspection viennent d'universesimulator (lus toutes les 5 min), la tempête de la sirène, un nouveau
  titulaire de « qui est qui ». « Quoi de neuf ? » et les mots de chaque nouvelle ont une réponse écrite, en français ou
  en anglais. Conditions des dialogues : `world.news_convoy`, `world.news_storm`, `world.news_inspection`,
  `world.news_office`. Le studio le montre page « Histoire ».

## 5. Suite

- **Social, niveau 3** : choix du partenaire par affinité, relations gardées dans le
  SQLite du client, ouverture du bavardage par le modèle (aujourd'hui une réplique
  écrite ; un PNJ qui a un modèle répond par lui).
- **Métiers découpés** : remplacer `routine` du magasinier par des opérateurs (prendre
  à la réception, poser en zone, ranger), avec des faits `has.*` ; mêmes actes.
- **Objets intelligents** : un bâtiment annonce ce qu'on y fait (manger, dormir,
  travailler) ; les places viennent de la perception plutôt que des noms.
- **Accueil** : saluer un joueur comme but réactif (`nearby.player`), interrompant.
- **Coûts** : mesurer à quelques centaines de PNJ ; niveau de détail selon la distance
  aux joueurs.
