# NPC Client & Studio — client dédié en Rust et création de comportements (conception)

Statut : **cerveau sans interface, définition v1 (YAML) et mémoire locale
implémentés** au 2026-11-25 (`src/client/`, binaire `npc-client`, exemple
`config/client/villager.yaml`). Le client porte le LLM, la mémoire, le GOAP et le
choix des actions ; il **n'a ni jeton de jeu ni session Horizon** : perception et
actes passent par la gateway (`NPC_GATEWAY.md`, décision du 2026-11-25, qui remplace
§1.1, §4.4 et §9 sur ce point). Même crate que le service : `npc-core`, SDK, Studio
et distribution restent à faire. Véhicules : compétences demandées à la gateway, si le jeton les accorde.
**Emploi du temps et lieux** (2026-11-28) : la définition porte un `schedule`
(grille d'heures planétaires comme `config/schedules.yaml` : `T` au travail, `.` repos) ;
`home`, `work_place` sont des coordonnées **ou un nom de lieu** (`depot`, `garage`…, liste
dans `llm/geography.rs`) que le client cherche parmi les structures qu'il voit ;
`going_to_work` et `go_home` suivent l'heure (exemple de définition :
`config/client/guide.yaml`). Repas et activités obligatoires ont été retirés le 2026-11-30
(rien en jeu) ; ils reviendront avec le jeu (voir `design/README.md`). Restent au service :
affectation des rôles, coordination des dépôts, actions de stockage (actes « prendre /
poser » à ajouter à la gateway).
**Un client porte plusieurs PNJ** : il demande à la gateway la liste de ceux de son
jeton (toutes les 60 s) et joue chacun avec sa définition (`npc: <id ou nom>`) ou la
définition commune (sans `npc`) ; une mémoire par PNJ dans `NPC_MEMORY_DIR`. Le harnais valide
la sortie du modèle, puis le client se pose les mêmes questions que la gateway
(`gateway/gate.rs`) avant d'envoyer : un refus prévisible ne coûte pas d'appel. (Conception rédigée le 2026-11-22, branche
`feat/npc-llm-harness`). Complète `NPC_GATEWAY.md` (portail de modération),
`NPC_LLM_HARNESS.md` (harnais actuel) et `NPC_ROADMAP_COMPORTEMENTS.md`.

Périmètre : ce que contient le client, comment l'extraire du service actuel,
le format de définition d'un PNJ, l'interface graphique (« Studio »),
l'authentification, la distribution, le phasage. Pas de code.

---

## 1. Objectifs

1. **Un binaire Rust** qui fait tourner un PNJ comme un joueur : session
   Horizon, perception, cerveau (LLM du propriétaire), actions de base. Il
   décharge le serveur de l'inférence **et** du corps du PNJ.
2. **Un Studio graphique** qui permet de **créer et tester des comportements
   sans écrire de code**, de façon accessible à un joueur non technique.
3. **Un format de définition unique** : la même définition de PNJ sert au
   client (mode B), au service hébergé (mode A) et au Studio. On crée une fois,
   on choisit où ça tourne.
4. **Aucune confiance accordée au client** : pour le serveur, c'est un client
   de jeu comme un autre (`NPC_GATEWAY.md` §3). Le client apporte le confort,
   jamais la sécurité.

### Non-objectifs

- Pas de code arbitraire exécuté dans le service `npc`.
- Pas d'outils d'économie (`pay`, `wallet`, `social_status`) dans le client
  distribué (voir §9).
- Pas de routine de travail serveur (dépôts, planning d'équipe) : elle reste
  dans le service.

---

## 2. Le code actuel se découpe bien

J'ai mesuré où le code touche la base et les services serveur
(`sqlx`, `crate::db`, `Services`, `keycloak`, `schedule`, `clock`, `config`) :

| Module | Couplage serveur | Remarque |
|---|---|---|
| `horizon/`, `world/`, `planning/`, `world_data/` | **aucun** | réutilisables tels quels |
| `llm/` | `crate::events` (→ base) et `crate::player_api` (→ jetons) | la mémoire est **déjà** un trait (`MemoryStore`) |
| `actions/` | `manual.rs` (base) ; 11 fichiers importent `crate::depot` (type `DepotRole`) ; `llm_turn.rs` utilise `player_api` | une seule dépendance réelle, le type `DepotRole` |
| `npc/` | `runtime.rs`, `manager.rs`, `assign.rs` : base, manager, services | c'est là que vit le couplage |
| `npc/spec.rs`, `npc/state.rs` | aucun | à déplacer dans le noyau |

Conséquence : **extraire un noyau est un travail de refactorisation modéré, pas
une réécriture**. Les points de couture à ouvrir :

| Couture | Aujourd'hui | Cible |
|---|---|---|
| Journal d'événements | `EventSink` concret (écrit `npc_events`) | trait ; serveur = base, client = journal local + `report` vers la gateway |
| Mémoire | trait `MemoryStore` (impl `PgMemoryStore`) | client : **stockage local** (SQLite ou JSON), exposé par le SDK (§4.5) ; le serveur n'en héberge pas |
| API joueur | `PlayerApi` concret (Social, Économie) | derrière une *feature* Cargo, désactivée dans le client |
| Rôle de dépôt | `DepotRole` dans `depot.rs` (avec `DepotWorkforce`) | déplacer le type seul dans le noyau ; le reste reste serveur |
| Configuration | `Config::from_env` | le client a sa propre configuration (fichier + variables) |
| Services de session | `Services` (pool, clock, schedule, tokens…) | un petit trait « environnement de session », deux implémentations |

---

## 3. Découpage proposé

```
npc/ (espace de travail Cargo)
 ├─ crates/npc-core      noyau partagé, sans base de données
 │    spec, state, world, horizon, planning, world_data,
 │    llm (backend, harnais, perception, intent, mémoire en trait),
 │    actions « joueur » (voir §4), définition de PNJ (§5)
 ├─ crates/npc-server    le service actuel : admin, db, manager, keycloak,
 │                       schedule, depot, actions de travail, gateway
 ├─ crates/npc-sdk       façade publique et stable au-dessus de npc-core :
 │                       mémoire, définition, canal de contrôle (§4.5)
 ├─ crates/npc-client    binaire sans interface : npc-client run <définition>
 └─ crates/npc-studio    interface graphique (§6), s'appuie sur npc-sdk
```

Points d'attention :
- **Migration de l'arborescence** : le `Dockerfile`, le `Makefile`, la CI et le
  chart Helm de `npc` supposent un seul crate. Étape à planifier à part
  (variante moins risquée : garder le crate `npc` en place, ajouter `npc-core`
  progressivement, déplacer ensuite).
- **Dépendances Git épinglées** (`horizon_protocol`, `ds_protocol`) : le
  client doit parler **exactement** la même révision de protocole que le
  serveur de jeu. Prévoir une négociation de version au démarrage et un refus
  net d'un client trop ancien.
- **Taille et dépendances** : `sqlx`, `axum`, `aes-gcm`, `jsonwebtoken`,
  `fake` restent côté serveur ; le noyau n'en dépend pas.

---

## 4. Ce que fait le client

### 4.1 Actions embarquées (palier P0–P2 de `NPC_GATEWAY.md` §8)

| Famille | Actions | Remarque |
|---|---|---|
| Conversation | `llm_turn` (dialogue, intentions, mémoire) | cœur du client |
| Déplacement | `go_to_place`, `go_to_point`, `follow_player`, `take_a_walk` | dépendent de `world_data` |
| Véhicules | `vehicle_access`, conduite (`driving/`, `drive_to_factory`) | P2, accordés explicitement |
| Salutation | `detect_player_and_greet` | souvent remplacée par le LLM |

Restent côté serveur : `going_to_work`, `depot_*`, `reception_players`,
`go_sell_object`, planning d'équipe, `check_vehicle_components`.

### 4.2 Données de monde

`world_data` charge des fichiers (villages, graphe routier, exports de scènes
Godot, `config/world/<planète>/poi.json`). Le client doit disposer de ces
données **à la bonne version** :

- publier un **paquet de données** versionné (empreinte + numéro) servi par le
  projet ;
- le client le télécharge, vérifie l'empreinte, refuse un paquet inconnu ;
- le serveur de jeu annonce la version attendue.

### 4.3 Cerveau

- Backends d'inférence : le backend compatible OpenAI actuel (Ollama,
  LM Studio, API tierces), via le trait `ModelBackend` ; d'autres backends
  se branchent sans toucher au reste.
- **Clés d'API** : stockées localement (trousseau du système si possible),
  **jamais envoyées au serveur**, jamais dans une définition exportée.
- Budget : plafond de tokens, débit et concurrence **configurables côté
  client** (le propriétaire paie son propre calcul).
- Repli : modèle muet ou lent ⇒ le PNJ se tait ou reprend sa routine locale,
  comme `llm_fallback` aujourd'hui.

### 4.4 Canal de contrôle (modération)

Le client ouvre le canal de `NPC_GATEWAY.md` §8 avec **le même JWT que pour
Horizon**, annonce `hello`, publie `state`, exécute les `order` de la
modération (**faire taire**, **déplacer**) et acquitte chacun. La modération ne
peut pas agir à la place du PNJ (hors périmètre, `NPC_GATEWAY.md` §12). Il
répond aussi aux **requêtes de mémoire** (§4.5).

**Règle de conformité.** Le client dédié existe pour rendre ces interventions
possibles : un compte de PNJ de joueur qui **n'a pas de canal de contrôle
actif** (heartbeat) n'a pas le droit de rester en jeu. Passé un court délai de
grâce, le serveur le fait taire puis l'expulse (`NPC_GATEWAY.md` §3). Le
protocole étant public via le SDK, un client tiers **conforme** reste possible ;
le client dédié en est l'implémentation de référence.

### 4.5 Mémoire locale et SDK

**Principe : le calcul et les données restent chez le propriétaire.** La
mémoire d'un PNJ du client (notes `remember`, fil de conversation) est stockée
**localement**, derrière le trait `MemoryStore` existant. Le serveur n'en
héberge pas, ce qui est cohérent avec l'objectif de le soulager. (Un PNJ en
mode A, qui tourne dans le service, garde sa mémoire côté serveur : *la
mémoire vit là où vit le cerveau.*)

Le **SDK** (`npc-sdk`) donne un accès programmatique à cette mémoire et aux
autres données du PNJ :

| Capacité | Utilisateur | Détail |
|---|---|---|
| Lister, chercher, lire, éditer, supprimer des notes | propriétaire (Studio, scripts) | local, sans réseau |
| Exporter / importer la mémoire | propriétaire | changer de machine, sauvegarde manuelle |
| **Répondre aux requêtes de la gateway** | modération | `memory.list`, `memory.get` ; ordre `forget` (`NPC_GATEWAY.md` §8) |
| Lire et valider la définition du PNJ | Studio, CLI | voir §5 |
| Ouvrir le canal de contrôle | client | voir §4.4 |

Règles pour les requêtes de modération :

- réservées aux rôles de modération, **paginées et bornées en taille** ;
- chaque lecture ou suppression est **tracée** côté gateway (`mod_memory_read`,
  `mod_forget`) ;
- le propriétaire voit dans le Studio qu'une lecture a eu lieu et par quel rôle.

Limites à assumer :

- **la mémoire n'est pas vérifiable côté serveur.** Un client modifié peut
  refuser de répondre ou répondre faux. Les moyens de modération qui ne
  dépendent pas du client restent : le silence et l'expulsion côté serveur, et
  les **conversations observées côté serveur** (si le chat est journalisé,
  point à vérifier) ;
- **données personnelles** : les notes d'un PNJ peuvent mentionner des joueurs.
  Le propriétaire devient détenteur de ces données : bornes de taille et de
  durée de conservation par défaut, suppression à la demande d'un joueur (via
  `forget`), information claire dans les conditions d'usage ;
- **perte de la machine** : sans sauvegarde, la mémoire disparaît (§14).

### 4.6 Modes d'exécution

| Mode | Usage |
|---|---|
| `npc-client run def.yaml` | sans interface, pour un serveur ou un conteneur |
| `npc-client check def.yaml` | validation seule (utile en CI) |
| `npc-client release <id>` | relâcher un de ses PNJ (compte supprimé) |
| `npc-client export <id> <fichier>` | céder un PNJ : paquet (mémoire, besoins, promesses) et code de transfert, valable 15 min |
| `npc-client import <fichier> [définition]` | prendre un PNJ cédé par un autre client |
| Intégré au Studio | lancement et observation d'un PNJ depuis l'interface |

**Ses PNJ, c'est le client qui les déclare** (2026-11-29). À chaque tour (60 s), il
ouvre le canal de gestion, lit la liste des PNJ de son jeton, puis :

- une définition avec `npc:` joue ce PNJ-là (déjà au jeton, réclamé par exemple) ;
- une définition sans `npc:` garde `count` PNJ (1 par défaut) : le client déclare ceux
  qui manquent, sous son `name` s'il n'y en a qu'un, avec des noms générés sinon (ou
  `numbered: true` : `name` suivi d'une lettre, « Parleur A », « Parleur B »…), et
  retient dans son SQLite lesquels sont à elle ;
- avec des gabarits de rôles (`NPC_ROLES`), `NPC_POPULATION` dit combien de PNJ il garde
  pour les rôles (magasiniers, villageois) : le client du cluster ;
- avec `NPC_USIM_URL` et `NPC_USIM_CLIENT_SECRET` (compte de service `NPC_USIM_CLIENT_ID`, `svc-npc-client` par
  défaut ; jeton via `NPC_USIM_TOKEN_URL`), il lit les **notables** que universesimulator veut incarnés (les titulaires
  d'un poste : maire, marchand) : un PNJ déclaré par notable, retenu dans le store sous `notable:<uuid>`, joué sur
  une définition bâtie du caractère du notable (`client/embodiment.rs`), puis rendu à sa mort. Le PNJ garde son nom ;
  le notable prend son visage (le simulateur met son `appearance_uuid` à l'id du PNJ). La gateway ne porte rien de
  cela. Le village où Horizon a fait apparaître le PNJ n'est pas encore relevé (`arrivalVillageId` reste vide) ;
- les **citoyens à qui on parle souvent** (`client/settlers.rs`, `NPC_SETTLERS`, 4 par défaut, `0` : aucun) : un citoyen
  de la foule qui a répondu à au moins 10 phrases de joueurs reçoit un PNJ à lui (`citizen:<id>` dans le store), avec
  son nom, son visage et ses souvenirs. Le client le demande (`crowd_settle`), le serveur de jeu le met à la place du
  citoyen, hors de la vue des joueurs. Leur nombre ne dépasse jamais `NPC_SETTLERS` : quand tout est pris, celui à qui
  personne n'a parlé depuis le plus longtemps (un jour au moins) laisse sa place à un nouveau ; après sept jours sans un
  mot il la quitte de toute façon. Il redevient alors un citoyen de la foule, même nom, même visage, mêmes souvenirs,
  jamais à moins de 40 m d'un joueur. Les souvenirs sont au citoyen, pas au corps qu'on lui prête : il reconnaît un
  joueur dès la deuxième fois. Sa journée est celle du plan de la foule (`lent` : `h`, `w`, `t`) : au travail, puis en
  promenade le soir ; la nuit, rentré chez lui, il quitte le jeu et la foule le reprend jusqu'au matin ;
- les **noms** : un PNJ ne connaît le nom d'un joueur que si celui-ci l'a dit devant lui (`WorldView::meet`, table
  `names`) ; avant, le modèle ne le reçoit pas. Un citoyen qu'on aborde se tourne, fait signe et laisse parler. Sans
  modèle, il répond par écrit à ce qu'on demande à n'importe qui (`npc/small_talk.rs` : nom, métier, nouvelles, bonjour, au revoir) ;
- **suivre un joueur** (`actions/follow_player.rs`) : jamais le premier venu. Un PNJ dont la définition a l'outil `follow` (un guide)
  vient toujours ; un citoyen promu, seulement hors travail et avec qui il apprécie (affinité d'au moins 10) ; tout autre
  PNJ refuse, un citoyen prêté aussi. On sème un citoyen (plus de 12 m pendant 5 s) ; il s'en retourne après
  une minute sans un mot, ou à la sirène. Un sur deux fait quelques pas derrière qui part sans répondre à sa question ;
- le **bouche-à-oreille** (`mind/rumor.rs`, `Kind::Word`) : ce qu'un PNJ note d'important sur un joueur est répété aux
  autres du village après deux minutes, et n'est jamais redit qu'à ce joueur ; en mémoire du client, perdu s'il redémarre ;
- l'**apparence** (`client/looks.rs`) : le champ `appearance` de la définition (un aspect tel que le créateur de
  personnage l'écrit) ; sinon un aspect préparé pour le rôle (`mayor`, `merchant` : âge et tenue) ; sinon, si le corps
  que le jeu tire de l'id ne va pas avec le prénom (`npc/sex.rs`), un aspect du bon sexe. Envoyée en début de session
  (`set_appearance`), gardée par le jeu. Les aspects préparés (`client/looks.yaml`) sont écrits par
  `DyingStar/tools/npc/npc_looks.tscn`. Le modèle sait aussi par le prénom s'il parle au féminin ou au masculin ;
- un PNJ qui n'est plus à son jeton (cédé, supprimé) est oublié ; seuls ceux que la
  gateway laisse jouer (interrupteur global, modération) entrent en jeu.
- **Qui est qui** (`client/who.rs`) : chaque habitant connaît de nom le directeur du village, ses offices (Second,
  Greffier…) et les dirigeants qui y vivent, et sait lequel il est lui-même. Le modèle le reçoit dans le persona ; « qui est
  le Second ? », « où est le directeur ? », « tu connais Lena Novak ? » ont une réponse écrite, en français et en anglais,
  sans modèle. Le serveur de jeu donne les titulaires (`lent` : `p`) et le garde tout proche (`u`), universesimulator le
  directeur. Un dialogue ou une esquive écrits par la narration passent avant.

**Distribution aux joueurs** (2026-11-29) : une archive par système (Linux, Windows, macOS
Intel et Apple), publiée par `.github/workflows/release-npc-client.yaml` sur une étiquette
`npc-client-v1.2.3` (à la main : archives seulement). Elle contient le binaire (studio
embarqué), `config/` et le mode d'emploi `LISEZMOI.md` (`docs/INSTALL_CLIENT.md`) ; en
local : `make studio`, `cargo build --release --bin npc-client`,
`scripts/package-client.sh <version> <cible>`.

- Lancé d'ailleurs (un double-clic), le client se place dans son dossier (celui de
  `config/`).
- **Premier lancement** : sans `NPC_GATEWAY_URL` ni `NPC_GATEWAY_KEY`, le studio demande
  l'adresse du jeu et la clé, les vérifie auprès de la gateway et les garde dans
  `npc-client.env` à côté du client (lisible par son seul propriétaire) ; le client démarre
  ensuite sur la même adresse.
- Il ouvre son studio dans le navigateur (`NPC_OPEN_BROWSER=0` : non ; jamais hors de la
  machine).
- Vérifié ici : l'archive Linux (8,9 Mo), lancée depuis `/`, retrouve son dossier, sert sa
  page de première connexion, refuse une fausse clé, garde la bonne et démarre. Windows et
  macOS : à vérifier au premier passage du workflow.

**API du client** (2026-11-29, `src/client/api.rs`, spécification `client-openapi.yaml`) :
ce que le propriétaire d'un client voit et décide de ses PNJ, base de sa page dans le
navigateur. L'API de la gateway (`openapi.yaml`) reste celle des admins ; tout ce qui est
passé au client y est : déclarer un PNJ, le relâcher, le mettre en pause ou l'en sortir,
le céder (`export` → `import`), lire et effacer sa mémoire, voir ce qu'il fait (rôle,
statut, but, besoins, promesses, ce qu'il sait des services du jeu).

- Écoute : `NPC_CLIENT_API_BIND` (`127.0.0.1:9500` par défaut, `off` : aucune). Un port
  pris laisse le client jouer, sans API.
- Hors de la machine (`0.0.0.0:…`), un jeton est exigé (`NPC_CLIENT_API_TOKEN`, 16
  caractères au moins, `Authorization: Bearer …`) ; sans lui le client refuse de démarrer.
- Une demande (déclaration, pause…) relance aussitôt un tour avec la gateway.
- Le flux en direct (`GET /api/live`, événements serveur) ne peut pas porter d'en-tête :
  avec un jeton, la page demande un **ticket** (`POST /api/live/ticket`, à usage unique,
  30 s) et le met dans l'adresse. Le jeton n'apparaît jamais dans une adresse (journaux,
  historique) ; le studio le garde pour l'onglet seulement (`sessionStorage`).

**Serveur MCP** (2026-11-29, `src/client/api/mcp.rs`) : l'assistant IA du joueur (Claude,
Cursor…) gère ses PNJ et écrit leurs comportements avec les outils du studio, sous les
mêmes vérifications. **Tout ce que fait le studio** est aussi un outil (mêmes routes de l'API,
mêmes contrôles ; 53 outils, mis à jour le 2026-12-06). PNJ : `client_status`, `client_dashboard`,
`list_npcs`, `get_npc`, `declare_npc`, `pause_npc`, `resume_npc`, `release_npc` (destructif),
`export_npc`, `import_npc`, `get_npc_config`, `set_npc_config`, `reassign_npc`, `npc_logs`.
Mémoire : `read_memories`, `forget_memory`, `list_unheard`, `forget_unheard`. Tâches : `list_tasks`,
`give_task`, `cancel_task`. Comportements : `list_behaviours`, `get_behaviour`, `save_behaviour`,
`behaviour_history`, `restore_behaviour`, `delete_behaviour`, `import_behaviour`, `catalog`,
`list_definitions`, `try_dialogue`, `try_mind`. Personnages : `suggest_name`, `check_name`,
`rename_character`, `suggest_persona`, `talk_to_character`. Modèle de langage : `llm_settings`,
`set_llm_settings`, `test_llm`. Planning et villages : `list_schedule_patterns`,
`get_schedule_pattern`, `save_schedule_pattern`, `delete_schedule_pattern`, `import_schedule`,
`schedule_legend`, `get_activity_actions`, `set_activity_actions`, `list_villages`,
`set_workplace`, `delete_workplace`. Sauvegarde : `backup`, `restore`, `delete_characters`, `clear_old_npcs`. Règle : une route ajoutée à
l'API pour le studio reçoit son outil MCP. Ressources : la documentation des formats
(`npc://docs/dialogues`, `npc://docs/minds`, `npc://docs/client`). Un comportement invalide
est refusé avec la raison, pour que l'assistant corrige.

- HTTP (« Streamable HTTP », réponses JSON, sans session) : `http://127.0.0.1:9500/mcp`,
  par exemple `claude mcp add --transport http dyingstar-pnj http://127.0.0.1:9500/mcp`.
- stdio, pour un assistant qui lance une commande : `npc-client mcp [<url>]` relaie vers le
  client lancé, par exemple
  `{"mcpServers": {"dyingstar-pnj": {"command": "npc-client", "args": ["mcp"]}}}`.
- Droits par outil : le client d'un joueur (sans jeton), le jeton des machines et un compte
  `admin`/`supervisor` (connexion Keycloak) ont tous les outils. Un compte du personnel sans ces
  rôles ne voit et n'appelle que les outils en lecture (`readOnlyHint`) ; les autres sont refusés
  avec la raison. L'acteur journalisé est `mcp:<nom connecté>` (ou `mcp` avec le jeton).
- Même protection que l'API : jeton au-delà de la machine (`NPC_CLIENT_API_TOKEN`, aussi lu
  par `npc-client mcp`) ; sur la machine, seules les requêtes adressées à `localhost`
  (`Host`) et venant de sa propre page (`Origin`) passent, contre le *DNS rebinding*.

Connexion à la gateway (`NPC_GATEWAY_URL`, plusieurs séparées par des virgules, essayées
dans l'ordre) :

- `https://<hôte>:<port>/gateway/control` : **WebTransport** (HTTP/3), positions en
  datagrammes. Le chemin est obligatoire (sans lui, la session est refusée).
  `NPC_GATEWAY_INSECURE=1` accepte un certificat auto-signé (développement seulement).
  Vérifié le 2026-11-29 : client du cluster, 4 PNJ, ~350 datagrammes par PNJ et par minute,
  aller-retour d'un acte 1 ms.
- `wss://<hôte>/gateway/control` (ou `ws://` en local) : WebSocket.

---

## 5. Format de définition d'un PNJ

C'est le pivot du système. **Une définition = des données, pas du code.**

### 5.1 Contenu

| Bloc | Contenu | Existe déjà dans le code |
|---|---|---|
| **Identité** | nom, langue, apparence | `NpcSpec.name`, noms générés |
| **Persona** | personnalité, ton, savoirs, interdits | `LlmConfig` (persona) |
| **Contexte** | faits sur le monde ou le rôle, texte libre borné | à ajouter |
| **Outils** | liste cochée par palier | `llm.tools` |
| **Routine** | activités selon l'heure planétaire | motifs `schedule` |
| **Comportements** | profil d'actions, ordre, paramètres (rayon de promenade, pauses…) | `action_profile`, `action_config`, `action_timing` |
| **Règles** *(niveau 2, §7)* | déclencheur → action | à concevoir |
| **Modèle** | backend, modèle, température, budget | `LlmConfig` |

### 5.2 Une seule source de vérité

- Le format se **valide avec les structures Rust existantes**
  (`NpcSpec`, `LlmConfig::validate`) : le client, le serveur et le Studio
  partagent exactement les mêmes règles.
- Générer un **schéma JSON** depuis ces structures (par exemple avec le crate
  `schemars`) : le Studio **construit ses formulaires automatiquement** et
  valide en direct ; ajouter un champ côté Rust le fait apparaître dans
  l'interface sans second développement.
- **Versionné** (`format_version`), avec migrations. Un fichier plus récent
  que le client est refusé avec un message clair.
- Contient **zéro secret** (clés d'API, jetons).

### 5.3 Qui exécute une définition

| | Où | Contrôle |
|---|---|---|
| **Mode A** | service `npc`, soumise par le joueur, validée et revue | le serveur valide tout (outils autorisés, longueurs, contenu) |
| **Mode B** | `npc-client` chez le propriétaire | contrôles de jeu habituels + modération par la gateway |

Comme un fichier de définition est une donnée fournie par un joueur, il est
**non fiable** pour le serveur : borné en taille, filtré, passé dans les
mêmes validateurs (`validate.rs`, `LlmConfig::validate`).

---

### 5.4 Les parleurs : prêter un corps aux citoyens de la foule

Le jeu prête un PNJ dont le nom commence par `Parleur` au citoyen à qui un joueur parle (`DyingStar/docs/CROWD.md`).
La définition, à donner au client du cluster (N = conversations à la fois) :

```yaml
format_version: 1
name: Parleur
count: 6
numbered: true          # « Parleur A »… : sans cela, les noms sont générés et le jeu ne les reconnaît pas
action_profile: [llm_turn]
llm:
  tools: [say, no_op]
  persona: "Habitant du village, de passage. Parle peu."
```

Prêté, il prend le nom, le caractère et le métier du citoyen (`client/citizen.rs`), ne fait que parler, et n'écrit ni ne
relit de souvenirs : ils passeraient d'un citoyen à l'autre. Il faut un modèle actif sur le client, N places de plus au
jeton (`max_npcs`), aucun droit de véhicule ni de service.

**Reste à faire hors de ce dépôt** : `lent` et `crowd_talk` manquent dans `player_def.json` (jeu et Horizon). Horizon
écarte ces propriétés : le PNJ ne sait pas qu'il est prêté et le joueur ne reçoit pas la réponse.

## 6. Studio : l'interface graphique

### 6.1 Technologie

**Décision du 2026-11-29 : une page web servie par le client lui-même**, sur l'adresse de
son API (`127.0.0.1:9500` par défaut) : le joueur ouvre son navigateur, rien à installer de
plus. React + TypeScript, React Flow pour les canevas, Vite ; construite dans
`studio/dist` et embarquée dans le binaire `npc-client` (rust-embed). Code : `studio/`.

Les comportements écrits dans le studio sont gardés **dans le client** (SQLite, table
`content`), **versionnés** (historique, rétablir ; 50 versions par comportement), vérifiés
avant d'être gardés (une version invalide n'est jamais jouée) ; le YAML sert à les
échanger (export, import). Les fichiers livrés sont des modèles : la version du joueur du
même nom les remplace, la supprimer les rétablit. Un dialogue enregistré arrive aussitôt
aux PNJ en jeu qui l'ont ; un esprit ou une définition, à la session suivante.

Deuxième lot (fait) : **Esprits** : besoins (départ, évolution par heure, ce que le PNJ
ressent), caractère (fourchettes, mots), buts (ce qui les motive, avec un éditeur de courbe
et son graphe, importance, urgent, promesse possible), tâches (étapes, plusieurs façons de
faire avec leurs conditions), dialogues de l'esprit, opérations (avancé) ; et un **banc
d'essai** toujours visible : on règle besoins, caractère, présence d'un PNJ ou d'un joueur,
heure, et l'on voit la note de chaque but et pourquoi, le but choisi et son plan (mêmes
fonctions que les PNJ en jeu : `mind::bench`, `POST /api/minds/try`, outil MCP `try_mind`).
Quatrième lot (fait) : **Définitions** : un PNJ (ou plusieurs semblables) décrit par
questions : qui (créé par le client, combien ; ou un PNJ déjà au jeton), sa personnalité (parle
avec un modèle, qui il est, serveur et modèle, ce qu'il peut faire en parlant), son esprit
(et ses traits fixés), ses dialogues, ses lieux (genres de lieux), son emploi du temps
(grille cliquable, une case par heure planétaire), ce qu'il sait faire. Les définitions
enregistrées sont relues à chaque tour du client : une nouvelle fait créer ses PNJ
aussitôt, un PNJ déjà en jeu prend la sienne à sa prochaine entrée
(`GET /api/definitions/catalog` remplit les listes ; les serveurs de modèles sont nommés,
jamais leurs clés).

Troisième lot (fait) : **Règles** dans l'éditeur d'esprit, en chaîne façon n8n (Quand →
Si → Alors, un effet par carte), et un événement au banc d'essai (`docs/NPC_CERVEAU.md`
§3 ter).

**Personnage, modèle, PNJ** : un *modèle* sert à créer un *personnage* (une définition,
son esprit, ses dialogues) ; le client crée et joue les *PNJ* d'un personnage (« Mes PNJ »).
Un PNJ déclaré est gardé sous la **clé** de son personnage (nom de son fichier, ou son nom
dans le studio), plus sous son nom en jeu : on peut le renommer sans perdre ses PNJ (ceux
gardés sous l'ancien nom passent sous la clé au tour suivant). Deux personnages ne peuvent
pas avoir le même nom en jeu (409). `GET /api/npcs` donne `definition` (la clé) et
`definitionName` ; le studio relie l'un à l'autre (étiquette d'un PNJ, « Ses PNJ en jeu »).

Dix-huitième lot (fait, 2026-12-01) : **annuler / rétablir et comparer deux versions**. Sur le
canevas d'un dialogue, « Annuler » et « Rétablir » (et Ctrl+Z / Ctrl+Y, hors des champs de
texte, qui gardent le leur) : jusqu'à 100 étapes, un geste continu (une frappe, le déplacement
d'une carte) valant une étape (`dialogue/history.ts`). Dans l'historique des versions,
« Comparer avec : » choisit la version de référence (celle en service, ou n'importe quelle
autre) : on voit ce qui change entre la 3 et la 5, pas seulement avec la version en service.

Dix-septième lot (fait, 2026-12-01) : **le PNJ en direct dans son personnage**. Un onglet « En
direct » dans l'éditeur : ce que fait son PNJ (état, envie, geste) et son journal au fil de l'eau
(le même que sur la page du PNJ, avec ses niveaux), pour voir l'effet d'une modification pendant
qu'on travaille ; « Sa page » mène à ses tâches et à la modération. Hors jeu, il le dit.

Seizième lot (fait, 2026-12-01) : **persona assistée**. À partir de quelques mots (« bourru,
mineur, cœur tendre »), le modèle de langage propose la fiche de caractère d'un personnage
(`POST /api/characters/persona`, dans la langue du studio, 3 à 5 phrases, schéma `{persona}`) :
dans l'assistant de création et dans la section « Personnalité » du personnage. Le texte est posé dans
le champ, à relire et à corriger ; « Revenir à l'ancienne » le reprend ; rien n'est enregistré
tant que le personnage ne l'est pas. S'il y a déjà une persona, « Améliorer » la retravaille.

Quinzième lot (fait, 2026-12-01) : **créer et essayer un PNJ**. La création est un assistant
en trois étapes : *Qui* (le nom en jeu, tapé ou proposé par la gateway — `GET /api/names/suggest`,
message `suggest_name` —, vérifié dès « Suivant » : prénom et nom, libre dans tout le jeu),
*Quoi* (un modèle, ou rien), *Comment* (une phrase de caractère, et pour chaque trait de son
esprit : au hasard, plutôt bas, plutôt haut, avec les mots de l'esprit). Dans l'éditeur du
personnage, un onglet « Parler à lui » (`POST /api/characters/talk`) lui dit une réplique comme un
joueur, sans l'envoyer en jeu : ses dialogues écrits (enregistrés) répondent d'abord, puis son modèle
avec son ton, sa langue et le lore qu'il connaît, le personnage étant celui de l'écran. Chaque réponse
dit d'où elle vient (`source`) ; « Sans modèle » montre ce que les joueurs entendent quand il est
éteint. Rien n'est gardé : la conversation est renvoyée à chaque réplique et rejouée.

Quatorzième lot (fait, 2026-12-01) : **confort du studio**. Mes PNJ : recherche (nom, rôle,
village, sans tenir compte des accents) et filtres (actifs / désactivés, en jeu / hors jeu,
rôle), « 12 sur 46 », « Tout afficher » ; « Dupliquer… » un personnage sous un autre nom (son
esprit et ses dialogues copiés, son propre PNJ ; la création et la copie partagent
`createCharacter`). Un seul « Enregistrer » dans le personnage : le dialogue ouvert s'enregistre
avec lui, l'onglet porte un ● tant qu'il ne l'est pas. Contrôle de cohérence avant
d'enregistrer : ce que le client refuserait (aller travailler sans lieu de travail ni emploi du
temps, parler sans personnalité) bloque ; ce qui le laisserait muet ou perdu (personnalité sans modèle activé,
dialogue nommé inexistant) avertit.

Treizième lot (fait, 2026-12-01) : **le client du cluster en WebTransport d'abord**.
`NPC_GATEWAY_URL` peut lister plusieurs adresses (essayées dans l'ordre) : en dev, le client
du cluster prend `https://<release>-gateway:9443/gateway/control` (QUIC, positions en
datagrammes, comme les joueurs) puis `ws://<release>:9400/gateway/control` en repli (UDP
bloqué). `NPC_GATEWAY_CA` (un PEM) s'ajoute aux autorités du système : le client du cluster
fait confiance au certificat de la gateway lui-même (monté depuis son Secret, noms du Service
ajoutés à ses `dnsNames`), sans désactiver la vérification. `NPC_GATEWAY_HTTP` donne l'adresse
HTTP de la gateway (reprise des PNJ de develop, `/gateway/legacy`) : elle ne se déduit plus
de l'URL `ws://`, qu'une adresse WebTransport n'a pas.

Douzième lot (fait, 2026-12-01) : **le studio et le panneau d'administration, un seul
utilisateur**. Le panneau supervise (modération, jetons) et renvoie au studio du cluster pour
la vie des PNJ (ADR 0027 de l'adminpanel). Sans session, le studio demande d'abord à Keycloak
sans rien afficher (`prompt=none`) : connecté au panneau (même realm), on revient aussitôt,
sur la page demandée ; sinon le bouton de connexion (un essai par onglet, jamais de boucle).
Un rechargement garde l'onglet connecté (jeton de renouvellement). Avec
`NPC_CLIENT_ADMIN_URL` (chart : `clusterClient.adminUrl`), `GET /api/auth` donne `adminUrl`
et le studio relie le panneau (menu) et, sur la page d'un PNJ, sa modération
(`/npcs/<id>?tab=moderation`, nouvel onglet).

Onzième lot (fait, 2026-12-01) : **connexion Keycloak au studio du client du cluster**.
Avec `NPC_CLIENT_OIDC_ISSUER` (et `_JWKS_URL`, `_CLIENT_ID`, défaut `npc-studio`), l'API du
client accepte les jetons du staff, validés par le module `auth` du service : lecture avec un
rôle de modération, modification avec `admin` / `supervisor` ; l'auteur des changements est
celui qui s'est connecté (`X-Npc-Actor` réécrit). Le jeton technique reste pour le BFF du
panneau. `GET /api/auth` dit comment se connecter ; le studio fait code + PKCE sur le client
public `npc-studio` (créé par le job de bootstrap Keycloak, section 5b), garde ses jetons pour
l'onglet et les renouvelle. En dev, le studio du cluster est à http://admin.dyingstar.local/studio-pnj/.
Côté joueur : l'exemple d'adresse du premier lancement est en `https://…`, et Réglages ›
Connexion au jeu garde après coup une connexion non mémorisée (`POST /api/settings/connection`).

Dixième lot (fait, 2026-12-01) : **le store du client du cluster sur Postgres**. Le store
(`client::store`) passe par le pilote `Any` de sqlx : un seul code, deux moteurs. Le client
d'un joueur garde son fichier SQLite ; avec `NPC_STORE_URL=postgres://…`, celui du cluster a
**sa propre base** (`npc_client`, rôle `npc_client`, dans l'instance CNPG `npc-db` : ni la base
ni le rôle de la gateway, qui ne lit pas ses données), et son pod ne garde plus rien. SQL
portable (paramètres `$n`, `CAST(… AS …)` des paramètres nullables, pas de `LIMIT -1`), schéma
Postgres dérivé du SQLite (entiers 64 bits, `BIGSERIAL`). Toute la suite de tests passe aussi
sur Postgres : `NPC_TEST_STORE_ON_POSTGRES=postgres://…/postgres cargo test` (chaque store de
test est alors une base Postgres neuve). Chart `kubernetes/service-npc` :
`clusterClient.store.postgres`, `database*/02-client-database.yaml` (CNPG `Database`) et le
rôle géré dans `00-cnpg-cluster.yaml` ; en preprod, le client du cluster est activé (sans lui,
les PNJ de develop migrés ne joueraient plus), ses secrets créés hors dépôt.

Neuvième lot (fait, 2026-12-01) : **le modèle de langage réglé dans le studio**. Page
Réglages : activé ou non, serveur (adresse, clé), modèle, délai, appels simultanés, autres
serveurs par nom, par-dessus `LLM_*` champ par champ (`client::llm_settings`, table
`llm_settings` du store). Les clés sont écrites, jamais relues par la page (`apiKeySet`).
Enregistrés, ils sont en service aussitôt : le client refait son moteur de modèle et reprend
ses PNJ. « Tester la connexion » (`POST /api/settings/llm/test`) interroge `GET /models` du
serveur et propose ses modèles. Une clé posée ici passe avant `api_key_env` d'un fournisseur.

Huitième lot (fait, 2026-11-30) : **seulement ce que le jeu a, des ids techniques, et
develop migré**.
- Les PNJ ne font que ce que le jeu permet : marcher, parler, le travail du dépôt (porter,
  ranger, le comptoir), suivre un joueur. Retirés (les mécanismes restent, pour y revenir
  pas à pas) : faim, fatigue, manger, dormir, repas et activités obligatoires des horaires
  (lettres `t r a l` → `T` ou `.`), `meal_place`/`mandatory_place`, la cantinière (remplacée
  par un guide du village, `config/client/guide.yaml`, dialogue `village_guide`), les
  actions vides (`check_vehicle_components`, `go_sell_object`), la conduite et ses outils
  pour les PNJ (le jeu refuse leurs actes ; le code reste aux compétences de la gateway).
  Les données de conception du village vont dans `design/` (jamais chargées).
- `claim_reception` / `release_reception` passent enfin la gateway (`Act`), contrôlés
  (« dépôt à portée » pour prendre le comptoir) : la coordination du dépôt marchait à vide.
- Ids techniques partout (API, YAML) ; le studio les traduit par catégorie
  (`label(category, id)`, clés `action.*`, `place.*`, `activity.*`, `status.*`…), et un test
  Rust vérifie que chaque id offert a ses mots en français et en anglais.
- Develop migré sans perte : la migration 0009 met de côté (`legacy_*`) ce que le service
  savait de ses PNJ ; au démarrage, le jeton du cluster prend les PNJ que nul jeton ne tient,
  et le client du cluster reprend une fois rôles, villages, postes, horaires et entrepôts
  (`GET`/`DELETE /gateway/legacy`, `src/client/legacy.rs`). Test d'intégration :
  `db::it::the_npcs_of_develop_survive_the_migration`.

Septième lot (fait, 2026-11-30) : **un personnage = un PNJ**. Le menu se réduit à Mes PNJ
et Modèles : Mes PNJ liste les personnages du propriétaire avec leur PNJ en jeu (et les PNJ
sans personnage : reçus, rôles) ; un nouveau PNJ se crée d'un modèle et d'un nom unique,
fixé à la création (plus de déclaration par prénom/nom, ni de « combien de PNJ ») ;
supprimer efface le personnage puis libère le PNJ. Les dialogues s'éditent sur leur canevas
dans l'onglet du personnage, les modèles directement. Le client répond une 404 JSON à une
route `/api/…` qu'il n'a pas (au premier lancement, le studio attend son état avant
d'afficher quoi que ce soit).

Sixième lot (fait, 2026-11-29) : **Personnages et modèles**. Les écrans Définitions et
Esprits sont réunis : un personnage est une définition avec sa propre copie d'esprit et
ses dialogues, édités ensemble (un esprit partagé devient sa copie au premier
enregistrement). Un **modèle** (`templates`, nouvelle sorte de contenu du client, jamais
jouée : définition + esprit + dialogues en un texte, `client::content::TemplateFile`) sert à
créer un personnage : le client en livre un par définition fournie, le propriétaire
enregistre les siens. Rien n'est partagé à l'écran : l'esprit et les dialogues d'un personnage ne se voient
que dans lui (un dialogue retiré est supprimé à l'enregistrement) ; seuls les esprits des
rôles ont leur page (« Rôles »), sur un client qui joue des rôles.

Cinquième lot (fait, 2026-11-29) : **la page d'un PNJ** (`#/npcs/<id>`) : ce qu'il fait,
ses journaux (suivis, filtrés par niveau) et ses tâches (en donner, en annuler), par les
routes d'opérateur du client ; **comparer deux versions** d'un comportement avant de la
rétablir (dans les trois éditeurs) ; l'adresse suit l'écran (recharger, Précédent, liens) ;
quitter un éditeur non enregistré demande d'abord ; des fenêtres de confirmation du studio
(plus de `confirm`/`prompt` du navigateur ; supprimer un PNJ fait taper son nom) ;
accessibilité (menu et onglets lisibles et pilotables au clavier, messages lus, focus
visible, une liste des répliques à côté du canevas) ; erreurs expliquées selon leur sorte
(jeton, jeu injoignable, refus…) ; types de l'API générés depuis `client-openapi.yaml`
(`npm run api` ; la construction échoue s'ils divergent) ; textes par clés stables
(`locales/fr.ts`, `en.ts`, vérifiées par le compilateur) ; vocabulaire aligné sur
l'interface admin.

Premier lot (fait) : **Mes PNJ** (en direct, créer, pause, donner, recevoir, supprimer) et
**Dialogues** (canevas : une carte par réplique, une flèche par réponse ; essai sans le
jeu ; versions). Public visé : des joueurs non techniques (modèles, formulaires guidés,
erreurs en langage courant, réglages avancés repliés).

### 6.2 Écrans

```
┌ Studio ───────────────────────────────────────────────────────────────┐
│ ① Identité & persona   ② Outils   ③ Routine   ④ Comportements        │
│ ⑤ Règles               ⑥ Banc d'essai   ⑦ En direct   ⑧ Publier      │
└───────────────────────────────────────────────────────────────────────┘
```

| Écran | Rôle | Principe |
|---|---|---|
| **① Persona** | nom, ton, savoirs, interdits, contexte | formulaire guidé, compteur de longueur, **aperçu du prompt** réellement envoyé |
| **② Outils** | cocher ce que le PNJ peut faire (parler, marcher, suivre, véhicules) | regroupés par palier P0/P1/P2 ; les outils réservés n'apparaissent pas |
| **③ Routine** | frise de 24 h planétaires : travail, repas, repos, libre | glisser-déposer ; réutilise les motifs de planning existants |
| **④ Comportements** | profil d'actions et leurs réglages | formulaires générés depuis le schéma ; ordre et couche (Goal/Routine/Ambient) visibles |
| **⑤ Règles** *(niveau 2)* | « quand… alors… » | constructeur visuel (§7) |
| **⑥ Banc d'essai** | tester **sans lancer le jeu** | conversation avec un monde simulé (scènes enregistrées), voir l'intention, le plan et la validation de chaque réplique |
| **⑦ En direct** | piloter le vrai PNJ | vue de ce que le PNJ perçoit, journal de décisions (`llm_turn`, `llm_plan`, `llm_step`), bouton d'arrêt |
| **⑧ Publier** | exporter, soumettre (mode A), lancer (mode B) | validation finale, rapport des problèmes |

**Tableau de bord.** Au-dessus de « Mes PNJ », un bandeau lu toutes les 5 secondes
(`GET /api/dashboard`) : PNJ en jeu / tenus, désactivés, bloqués par le jeu (interrupteur
global, modération) ; connexion à la gateway ; modèle (réponses, replis, vitesse médiane) ;
puis les PNJ à surveiller — ceux qui ont un avertissement ou une erreur dans les 10 dernières
minutes — avec un lien vers leur page.

**Sauvegarde du client.** `GET /api/backup` donne un fichier avec la dernière version de chaque
personnage, esprit, dialogue et modèle, et ce que chaque PNJ retient (souvenirs, besoins, promesses).
Rien ne quitte le client et personne n'est transféré — à l'inverse de l'export d'un PNJ, qui
le fait changer de main. `POST /api/backup/restore` remet le tout comme de **nouvelles versions** (rien
n'est écrasé) et ne rend la mémoire qu'aux PNJ qui n'en ont pas encore. Dans le studio : Réglages → Sauvegarde.

**Emporter les PNJ ailleurs (local → preprod).** Sur « Mes PNJ », « Tout exporter » (ou « Exporter les
affichés », selon le filtre) donne les personnages et leurs comportements, **sans les souvenirs des
joueurs** (`GET /api/backup?memories=false`, `&keys=a,b` pour quelques-uns) ; « Importer des PNJ » les
remet dans l'autre client, dont les PNJ sont alors créés dans son jeu. « Tout supprimer » télécharge
d'abord cet export puis efface les personnages, leurs dialogues, les portraits des notables et leurs
PNJ (`POST /api/characters/delete`) ; les notables et habitants que le jeu a créés restent. Les parleurs
ont leur propre section sur cette page. Les PNJ d'avant le studio, désactivés et sans personnage, ne
s'exportent pas ; « Supprimer les anciens PNJ désactivés » les retire du jeu par paquets de 100
(`POST /api/npcs/clear-old`).

**Mode simple et avancé.** Le studio commence en mode simple : un personnage se décrit par sa
personnalité, sa journée, ses buts et son caractère. Le mode avancé (menu de la barre latérale) ajoute
les besoins, tâches, règles, le détail des courbes, le serveur de modèle et les actions techniques.

**Situations gardées.** Sous le banc d'essai d'un esprit à soi, « Situations gardées » enregistre la
situation réglée (besoins, caractère, heure, événement) sous un nom ; « Comparer à une version… » la
rejoue sur l'esprit tel qu'il est et sur une version précédente, et marque d'un ≠ celles où le PNJ
ne choisit plus le même but. Les situations sont gardées dans le navigateur, par esprit.

**Pourquoi il agit.** Le journal d'un PNJ dit, quand il change de but, ce qui a pesé (chaque
motivation avec sa valeur) et le but arrivé juste derrière ; un repli du modèle y est aussi expliqué.

### 6.3 Principes d'ergonomie

- **Gabarits** de départ (villageois bavard, guide, magasinier… — seulement ce que le jeu permet vraiment : le chauffeur, le mineur ou le transporteur de cargaison viendront avec leurs actions de jeu) :
  l'utilisateur modifie un exemple qui marche plutôt que de partir de zéro.
- **Validation continue** avec messages en langage humain (« ce lieu n'existe
  pas sur la carte », « cet outil demande le palier P2 »).
- **Rien d'irréversible** : annuler/rétablir, versions de la définition.
- **Transparence sur le coût** : estimation des tokens et du temps par tour
  avec le modèle choisi.
- **Sécurité par défaut** : outils minimum cochés, rien de risqué sans geste
  explicite.

### 6.4 Banc d'essai : l'atout principal

Itérer sur une persona en jeu est lent. Le banc d'essai rejoue des **scènes
enregistrées** (instantanés de `WorldView` : joueurs, lieux, véhicules) contre
le cerveau choisi et affiche pour chaque réplique : l'interprétation
(`intent`), les outils proposés, la décision, la validation, la latence et les
tokens. Il s'appuie sur les mêmes briques que les tests `llm_live_*` actuels.

---

## 7. Niveaux de création de comportements

Un point d'honnêteté : **aujourd'hui, un « comportement » est une action écrite
en Rust**. Le Studio peut donc *paramétrer* l'existant mais pas *inventer* de
nouvelle logique tant que celle-ci n'est pas exprimée comme donnée.

| Niveau | Ce que fait le créateur | Prérequis | Disponibilité |
|---|---|---|---|
| **1 — Paramétrer** | persona, outils, routine, réglages des actions existantes | format de définition (§5) | MVP |
| **2 — Composer** | règles « déclencheur → but », buts planifiés, enchaînements | **compétences et faits du planificateur déclarés en données** (Lot A de `NPC_ROADMAP_COMPORTEMENTS.md`) | après le Lot A |
| **3 — Programmer** | extensions sandboxées (par ex. WebAssembly) | interface d'extension stable, bornes de calcul | éventuel, hors feuille de route actuelle |

La clé du niveau 2 : généraliser `planning/` pour que `Fact`, `Skill` et
`Goal` soient décrits en **YAML** plutôt qu'en Rust. Le Studio affiche alors
les compétences disponibles comme des blocs ; un créateur compose, le
planificateur trouve le plan, le validateur le borne. C'est la même évolution
que celle demandée par la feuille de route pour réduire le coût d'ajout d'un
comportement.

Exemples de règles de niveau 2, formulées pour un joueur :
- « Quand un joueur dit bonjour, le saluer, puis le suivre s'il le demande. »
- « À la tombée de la nuit, rentrer à la maison. »
- « Si un véhicule est en vue et qu'on me demande de partir, y monter. »

---

## 8. Arbitrage et modération dans le client

Le client réutilise l'arbitrage par couches du service, avec la couche
supplémentaire de `NPC_GATEWAY.md` §7 :

```
Override (modération)  >  Goal (but explicite / LLM)  >  Routine  >  Ambient
```

- un ordre de **déplacement** est une action `Override` à durée bornée ; après
  l'arrivée (ou `stop`) le PNJ reprend son comportement normal ;
- un ordre de **silence** n'est pas une action : c'est un drapeau d'état qui
  filtre toute parole au point d'envoi du chat. Le PNJ continue de percevoir,
  de se déplacer et de journaliser, mais ne dit plus rien ;
- le Studio affiche qu'un PNJ est **muet** ou **déplacé par la modération**, et
  par qui.

---

## 9. Authentification et compte du PNJ

Le client est un joueur : il lui faut un **compte de PNJ** et un token. La
gateway n'émet aucune identité (`NPC_GATEWAY.md` §1). **Cette question est
ouverte et structurante.** Pistes :

| Option | Principe | Avantages | Inconvénients |
|---|---|---|---|
| **A — Échange de jeton Keycloak** | le propriétaire se connecte (flux « device code » dans le Studio), puis Keycloak échange son jeton contre celui du compte de son PNJ | aucun secret de PNJ chez le client ; révocation centralisée | configuration Keycloak avancée (permissions d'échange), à valider |
| **B — Point d'accès du service `npc`** | le propriétaire présente son JWT à un point d'accès du service qui renvoie un **jeton court du PNJ** (via `TokenManager` existant) | réutilise le code actuel (mot de passe chiffré côté serveur) | réintroduit un émetteur d'identité dans le service `npc` (hors gateway) |
| **C — Secret par PNJ** | un secret affiché une fois, utilisé par le client | simple | secret longue durée chez un tiers, moins facile à révoquer |

Orientation : **B pour démarrer** (le code existe, le mot de passe ne quitte
jamais le serveur), **A en cible** si Keycloak le permet proprement. Dans les
deux cas : jetons **courts**, renouvelés tant que le PNJ n'est ni suspendu ni
en quarantaine ; **rôles restreints** pour la classe « PNJ de joueur » (pas
d'accès Économie, pas de transfert).

---

## 10. Sécurité, vie privée, distribution

| Sujet | Mesure |
|---|---|
| Client modifié | aucune confiance accordée : mêmes règles serveur que pour un joueur (`NPC_GATEWAY.md` §3) |
| Définition malveillante (mode A) | bornes de taille, validation `validate.rs` / `LlmConfig::validate`, revue et filtrage du contenu |
| Clés d'API du propriétaire | locales, trousseau système, exclues des définitions exportées |
| Conversations transmises à un modèle externe | information explicite du joueur, opt-out de ceux qui ne veulent pas être entendus par un PNJ de joueur |
| Mémoire du PNJ | **locale** au propriétaire en mode B, lisible par la modération uniquement via le SDK et la gateway (requêtes tracées, §4.5) |
| Binaires | signés, publiés avec empreintes ; mise à jour automatique ; refus d'un client incompatible avec le protocole du serveur |
| Données de monde | paquet versionné et vérifié (§4.2) |
| Journal local | rétention bornée, contenu de conversation chiffré ou purgeable |

---

## 11. Phasage

| Phase | Contenu | Livrable testable |
|---|---|---|
| **0 — Coutures** | ouvrir les traits (événements, environnement de session), *feature* `economy`, déplacer `DepotRole` | le service compile et passe ses tests, sans changement de comportement |
| **1 — Noyau** | `npc-core` extrait ; le serveur en dépend | idem ; build du noyau sans `sqlx` |
| **2 — Client sans interface** | `npc-client run` : session Horizon, `llm_turn`, `go_to_place`, `follow_player`, backend local, authentification de développement | un client pilote un PNJ de test contre un Horizon de dev |
| **3 — Format de définition** | schéma JSON généré, validation, gabarits, migrations de version | `npc-client check` ; une définition tourne en mode A et B |
| **4 — Studio MVP** | persona, outils, routine, comportements, banc d'essai, export | un non-développeur crée et teste un PNJ |
| **5 — En direct et modération** | canal de contrôle, silence, ordres de déplacement, requêtes de mémoire, vue en direct, trace de décisions | un modérateur fait taire et déplace un PNJ du client (`NPC_GATEWAY.md` phase 4) |
| **6 — Distribution** | binaires signés, mise à jour, paquet de données, **SDK documenté** (protocole de contrôle public), documentation | un tiers installe et lance son PNJ |
| **7 — Niveau 2** | constructeur de règles, planificateur déclaratif | un créateur compose un comportement sans Rust (dépend du Lot A) |

Les phases 0 et 1 sont des **refactorisations internes** utiles même sans
client : elles allègent le service et rendent le noyau testable sans base.

---

## 12. Tests

- **Noyau** : toute la suite actuelle (`world`, `planning`, `llm`, `actions`)
  doit passer inchangée à la phase 1.
- **Client sans interface** : Horizon simulé (rejeu de frames enregistrées),
  backend de modèle factice (l'oracle de `backend::testing`).
- **Définition** : propriété « toute définition valide pour le client est
  valide pour le serveur et inversement » ; fuzzing des fichiers de
  définition ; refus des versions inconnues.
- **Studio** : tests de schéma → formulaire ; scènes de référence du banc
  d'essai comme tests de régression de persona.
- **Compatibilité** : un client de version N−1 face au serveur de version N.
- **Sécurité** : un client modifié reste soumis aux contrôles de jeu ; une
  définition hostile ne contourne pas la validation.

---

## 13. Dépendances avec les autres documents

| Document | Lien |
|---|---|
| `NPC_GATEWAY.md` | canal de contrôle, silence, déplacement, couche `Override`, sanctions ; phase 4 de la gateway = phase 5 d'ici |
| `NPC_ROADMAP_COMPORTEMENTS.md` | Lot A (GOAP généralisé) ouvre le niveau 2 du Studio ; Lot B (contrat de déplacement avec Godot, navmesh côté Godot) rend les déplacements du client robustes |
| `NPC_LLM_HARNESS.md` | décrit le cerveau et les outils embarqués |

---

## 14. Questions ouvertes

1. **Authentification du client** (§9) : option A, B ou C ?
2. **Pile d'interface** : egui (MVP rapide) ou Tauri (interface riche) ? Dépend
   de l'ambition « grand public ».
3. **Migration de l'arborescence** : espace de travail complet, ou extraction
   progressive de `npc-core` sans déplacer le crate `npc` ?
4. **Paquet de données de monde** : qui le produit et le publie, avec quelle
   cadence ?
5. **Sauvegarde de la mémoire locale** (la mémoire est locale par décision,
   §4.5) : export/import manuel seulement, ou sauvegarde chiffrée optionnelle ?
   Et quelle durée de conservation par défaut des notes sur les joueurs ?
6. **Niveau 3** (extensions sandboxées) : le veut-on un jour, ou le niveau 2
   déclaratif suffit-il ?
7. **Plateformes** : Windows, Linux, macOS dès le départ ? Interface web via
   WebAssembly ?
8. **Licence et ouverture du code** du client et du format de définition.
9. **Support et mises à jour** : qui maintient la compatibilité de protocole
   avec Horizon quand sa révision change ?
