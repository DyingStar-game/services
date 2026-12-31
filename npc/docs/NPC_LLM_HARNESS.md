# NPC — harnais LLM (document de conception)

Statut : **lots 1 à 8 implémentés** (`src/llm/`, `src/actions/llm_turn.rs`,
`src/actions/follow_player.rs`, `src/admin/llm.rs`) : config, perception, outils
+ validateur, backend compatible OpenAI (Ollama, LM Studio), `decide`, action
`llm_turn`, mémoire (fil de conversation + notes en base, migration `0002`),
orientation par la carte du jeu (`llm/geography.rs`), journal `npc_events`,
compteurs et coupe-circuit admin. Reste : canaux chat/vocal (lot 9).

### Exploitation (lot 8)

| Endpoint (`/api/admin`) | Rôle | Effet |
|---|---|---|
| `GET /llm` | modération | configuration (sans clé), état du coupe-circuit, compteurs : tours, replis par cause, latence p50/p95, tokens |
| `PUT /llm` `{"enabled": false}` | admin | coupe le LLM de **tous** les PNJ à chaud (ils redeviennent scriptés) ; `true` le rétablit. Remis à `true` au redémarrage |
| `GET /npcs/{id}/memories` | modération | notes que le PNJ a écrites (les plus importantes d'abord) |
| `DELETE /npcs/{id}/memories/{memory_id}`, `DELETE /npcs/{id}/memories` | admin | supprime une note / toute la mémoire |
| `GET /debug/world` | modération | ajoute `places`, `orientation`, `frames`, `vehicles`, `players` (distance, dernière réplique), `object_types` : ce que le harnais voit |

Événements `npc_events` : `llm_turn` (info : déclencheur, réplique entendue
tronquée à 120 caractères, outil, latence, essais, tokens, raison), `llm_fallback`
(warn : cause `timeout` / `backend` / `rejected`…), `llm_memory` (note écrite),
`llm_switch`, `llm_memory_deleted`, `llm_memory_cleared`. Ils contiennent un
extrait de ce que disent les joueurs : même rétention que les autres
(`NPC_EVENTS_RETENTION_DAYS`).

### Taille du modèle (`llm::tier`)

Le propriétaire **déclare** la taille de chaque modèle dans le studio (Réglages → Taille des modèles ;
pour `LLM_MODEL` seulement : `LLM_MODEL_TIER=small|medium|large`). Le harnais ne la devine pas d'après
le nom. Un modèle sans déclaration est traité comme avant.

| | petit (≈ 4 B) | moyen | grand |
|---|---|---|---|
| consigne | courte, avec un exemple de réponse | complète | complète + consigne d'appui sur le contexte |
| échange relu | 4 dernières lignes | 8 | 16 |
| souvenirs relus | 3 | 6 | 12 |
| jetons générés (au moins) | ceux du PNJ | 160 | 320 |
| outils d'action | seulement si la phrase les demande (toujours) | selon `gate_actions` du PNJ | tous, d'emblée |

Pour régler ces chiffres sur son propre modèle : `LLM_ENABLED=true LLM_MODEL=… cargo test llm_live_tiers --
--ignored --nocapture` rejoue les mêmes tours sans déclaration puis en petit, moyen et grand, et affiche pour
chacun les tours valides, le bon outil choisi, le temps et les jetons par tour.

La limite `max_tokens` d'un PNJ reste si elle est plus haute que le minimum de sa taille. Le niveau
de `gate_actions` d'un PNJ ne compte que pour un modèle moyen ou sans déclaration.

### Outils (liste fermée, `llm.tools` par PNJ)

| Outil | Effet | Proposé au modèle quand… |
|---|---|---|
| `say` | réplique à l'interlocuteur | un joueur est à portée |
| `go_to_place` (+ `text`) | marche vers un lieu de la carte ou un repère, en continuant d'écouter | le joueur a dit quelque chose (pas à sa simple arrivée), PNJ debout |
| `wait`, `no_op` | rien | toujours |
| `remember` / `note` | écrit un souvenir | un magasin de mémoire existe |
| `stop`, `follow` | s'arrête / se remet à suivre le joueur | `stop` toujours, `follow` si un joueur est là et PNJ debout |
| `enter_vehicle` (+ `text`) | s'approche si besoin, ouvre la portière, s'assoit | un véhicule est en vue, PNJ debout |
| `exit_vehicle` | descend | PNJ assis **et** le joueur parle de descendre / sortir |
| `start_engine`, `stop_engine` | contact (`vehicle_ignition`) | PNJ au poste de conducteur, selon l'état du moteur |
| `drive_to` (+ `text`) | conduit le camion par la route jusqu'à un village d'usines de la liste (jusqu'à 3, le plus proche d'abord ; `usine` = l'usine habituelle du routage), se gare et descend | PNJ au volant **et** la phrase demande d'aller / emmener / conduire |
| `social_status` | lit `GET /api/me` + `/api/me/reputation` de Social avec **le token du PNJ**, le modèle dit corporation, groupe, réputation | `SOCIAL_URL` configurée **et** la phrase demande qui il est / pour qui il travaille |
| `wallet` | lit `GET /api/me/wallet` d'Économie (compte créé au premier appel, comme un joueur), le modèle dit le solde | `ECONOMIE_URL` configurée **et** la phrase demande combien il a |
| `pay` (+ `amount`, `text`) | `POST /api/transfers` vers **le joueur qui lui parle**, avec la taxe habituelle à sa charge | `llm.pay_max` > 0, la phrase demande qu'il donne de l'argent, pas de don dans la dernière minute ; montant validé dans `1..=pay_max` |

### Interprétation des phrases (`llm::intent`) : aucun mot en dur

Chaque réplique entendue est d'abord **interprétée par le modèle** (appel court, sortie
contrainte à une liste fermée : `stop`, `go`, `follow`, `enter`, `exit`, `start_engine`,
`stop_engine`, `drive`). Le code ne contient aucune liste de mots : « stop », « bouge
plus », « attends-moi là », « on se calme » ou une phrase en anglais sont comprises par
le modèle, quelle que soit la langue ou la tournure. Le résultat sert à deux choses :

- **couper net** ce que fait le PNJ (marche, suivi, montée, conduite) : `screen` /
  `interruptible` interprètent chaque réplique sans attendre le délai de politesse ;
- **ne proposer** au modèle de décision que les outils d'action que la phrase demande
  (`llm.gate_actions`), parce qu'un modèle de 4 B agit sinon sur tout ce qu'on lui dit.

Coût : un appel de ~130–200 ms avant la décision (une seule fois par réplique, mémorisé).
**Si le modèle ne répond pas** (délai, panne, sortie illisible) : un PNJ en mouvement
**s'arrête dans le doute** ; un PNJ à l'arrêt se contente de converser, sans outil d'action.
Mesure sur LM Studio, Qwen3 4B (`cargo test llm_live_intents -- --ignored --nocapture`) :
37/39 phrases comprises (français et anglais, 15 formulations non utilisées pour régler le
prompt), tous les ordres d'arrêt compris. Les tests unitaires remplacent le modèle par un
oracle de test (`backend::testing::keyword_oracle`), jamais compilé en production.

### Portée d'écoute

Un PNJ entend et répond aux joueurs jusqu'à `TALK_RANGE_M` (15 m, `llm::perception`) ; au-delà il ne
perçoit personne. Si le joueur est à plus de 2,6 m, il vient jusqu'à 2 m de lui.

### Deux PNJ LLM ensemble (garde-fou anti-boucle)

Côté serveur un PNJ ressemble à un joueur : ses répliques sont « entendues » par un autre PNJ.
Mesuré avec deux PNJ LLM côte à côte : 12 répliques en 100 s, saturation du modèle et lieux
inventés. Garde-fous (propriété répliquée `is_npc`) :

- une phrase de PNJ **n'est jamais interprétée** (un PNJ ne « commande » pas un autre : ni
  arrêt, ni déplacement) et n'ouvre aucun outil d'action ;
- un PNJ répond à un **autre PNJ** au plus `NPC_REPLY_BUDGET` (3) fois de suite ; ensuite il se
  tait. Une **personne** qui parle rend le budget, de même que `NPC_COOLOFF` (2 min) de calme.

### Répondre pendant qu'une autre action tient l'emplacement

Un ordre d'administration (tâche `go_to_position`…) ou un trajet scripté occupe l'unique
emplacement d'action : avant, le PNJ devenait sourd. `Action::chat_while_busy` / `run_chat`
permettent à `llm_turn` de répondre **de vive voix, en parallèle**, sans bouger ni interrompre
l'action en cours (outil `say` seul, un « stop » est entendu mais pas obéi).

### Routine de fond d'un PNJ LLM

Un PNJ LLM garde une routine scriptée : `action_profile` y mêle les actions du rôle (promenade
`take_a_walk` pour un villageois, planning pour un magasinier…) et `llm_turn`. L'arbitrage par
couches fait le reste : `llm_turn` (couche `Goal`) l'emporte dès qu'un joueur parle, la routine
reprend après. Pour ne pas s'éloigner d'un joueur qui parle, une **conversation en cours**
(`NpcState::in_conversation`, 20 s après chaque réplique entendue ou dite) suspend la promenade,
et une promenade en cours s'arrête quand on lui parle. Exemple de villageois qui discute :

```yaml
action_profile: [llm_turn, follow_player, take_a_walk]   # pas de detect_player_and_greet : le LLM salue
action_config:
  take_a_walk: { radius_m: 40.0, pause_s: 30, max_distance_m: 150.0 }
  llm: { tools: [say, stop, follow, …], persona: "…" }
```

### Venir, suivre, et latence

- **Il ne va vers personne de lui-même.** `follow_player` ne suit que le joueur qu'on a prié de
  suivre (outil `follow`, compris par le modèle) ; « stop » met fin au mode suivre. Un trajet
  guidé (`go_to_place`) ne le fait pas suivre ensuite.
- **Il vient vers qui lui parle** : une réplique entendue à plus de 2,6 m le fait avancer
  jusqu'à 2 m du joueur (déplacement ponctuel, en écoutant), sauf à l'arrivée d'un joueur
  silencieux, assis, en route ailleurs, sur un ordre d'arrêt ou quand il se met à suivre.
- **Latence** : une réplique coûte une interprétation (~0,2–0,3 s) puis une décision
  (~0,8–1,4 s pour ~1 200 tokens), soit ~1,5 s de bout en bout ; l'événement `llm_turn` porte
  `since_heard_ms`. Le budget d'un tour est `LLM_TIMEOUT_MS` (6 s par défaut) ; au-delà, le
  PNJ se tait (`llm_fallback`). **LM Studio traite une requête à la fois** : toute autre
  utilisation du même serveur (tests, autre client) fait attendre les PNJ et déclenche des
  silences. Délai minimal entre deux réponses au même joueur : 2 s.

### Aucune phrase toute faite

Quand une étape échoue ou se termine (« tu n'as pas pu t'asseoir », « vous êtes arrivés à F0001 »…),
le PNJ n'a pas de phrase écrite d'avance : `LlmTurn::report` note le **fait** dans le fil, puis le modèle
le formule en une phrase avec sa persona et la langue de la conversation (un tour court, outil `say`
seul). Si le modèle ne répond pas, le PNJ se tait et le fait reste dans le fil pour le tour suivant
(`llm_report` / `llm_report_failed` dans `npc_events`). Garde-fou : le prompt interdit d'inventer
raison, excuse ou promesse ; mesuré sur Qwen3 4B (`cargo test llm_live_reports -- --ignored
--nocapture`), les comptes rendus restent fidèles mais un petit modèle peut encore broder un détail.
Seuls restent en dur les textes des PNJ **scriptés** (`Hello {nom}`, « Posez la boite… »).

### Planification d'objectifs (prototype, `src/planning`)

Les outils véhicule ne sont plus des commandes de bas niveau que le modèle doit
enchaîner : ce sont des **buts** (`Aboard`, `EngineOn`, `EngineOff`, `Out`,
`Arrived`). Chaque compétence (`Approach`, `Board`, `StartEngine`, `StopEngine`,
`Exit`, `DriveTo`) déclare ses préconditions et ses effets sur des faits typés
(`VehicleVisible`, `NearVehicle`, `Aboard`, `Driver`, `EngineOn`,
`AtDestination`) tirés du monde (`facts_of`). Une recherche de plus court chemin
compose le plan :

| Ordre du joueur | Plan trouvé depuis la rue |
|---|---|
| « rentre dans le camion » | `Approach → Board` |
| « démarre le camion » | `Approach → Board → StartEngine` |
| « emmène-moi à l'usine » | `Approach → Board → StartEngine → DriveTo` |

Un outil n'est proposé au modèle que si un plan existe (pas de véhicule en vue :
aucun). `llm_turn::run_steps` exécute le plan et **revérifie le monde avant chaque
étape** ; une précondition devenue fausse (siège conducteur pris, trop loin…)
arrête le plan et le PNJ le dit. L'étape `Approach` marche en écoutant, puis le
reste du plan reprend à l'arrivée. Pour ajouter une chaîne (dépôt de marchandises…),
on déclare ses compétences et ses faits ; ni le planificateur ni le prompt ne
changent. Voir `planning::tests` (propriété : tout plan rejoué atteint son but).

### Arbitrage par couches, interruption unique, trace

- **Couches (`actions::Layer`)** : `Goal` > `Routine` > `Ambient`. Une couche plus haute
  l'emporte toujours, quelle que soit la priorité numérique, qui ne départage plus que
  les actions d'une même couche. Par défaut une action est `Routine` : aucun
  comportement existant n'a changé. `llm_turn` est `Goal` (un PNJ qui converse ne file
  pas à son poste en pleine phrase) ; la promenade, `go_to_point` et `follow_player` sont
  `Ambient`.
- **Un seul mécanisme d'arrêt** : `LlmTurn::interruptible` exécute n'importe quelle
  étape longue (montée, contact, descente, conduite) en écoutant, chaque réplique étant
  interprétée par le modèle (voir plus haut) ;
  `run_steps` le vérifie aussi avant chaque étape. Un arrêt entendu coupe le plan, il
  ne l'enchaîne jamais sur l'étape suivante.
- **Trace (`npc_events`)** : `llm_plan` (but, étapes, faits de départ) puis un
  `llm_step` par étape (`done` en debug ; `failed`, `precondition_failed`, `interrupted`
  en info). `GET /npcs/{id}/events` suffit pour savoir pourquoi un PNJ a fait — ou pas —
  quelque chose.

### Orientation

Le PNJ connaît sa position sur la carte (`config/world/<planète>/poi.json`) et
reçoit des lieux réels : repères en vue (garage = `vehicle_lift`, dépôts, mine,
village) et lieux de la carte à moins de 4 km, avec distance et direction.
`home` est toujours le dernier de la liste, décrit comme un domicile. Les
directions suivent la carte (nord = latitude croissante). Les déplacements sont
des lignes droites (`npc_go_to_position`) : pas de calcul d'itinéraire à pied.

Pour activer un PNJ : `LLM_ENABLED=true` + `LLM_BASE_URL` + `LLM_MODEL` sur le
service, `llm_turn` dans son `action_profile`, et un bloc `llm:` dans son spec
(`config/npcs.yaml.sample`). Il suffit qu'un des trois manque pour que le PNJ
reste scripté.

Périmètre : architecture, contrats, choix de modèle, risques. Pas de code.

---

## 1. Objectif

Aujourd'hui, un PNJ est piloté par un ensemble d'`Action` codées en dur
(`src/actions/`), sélectionnées par priorité et par plage horaire
(`allowed_actions`). Les conversations (`src/actions/conversations/`) sont des
stubs ou des phrases fixes (`greet`, lignes de `depot_reception_coordinator`).

Le but du harnais est de permettre à un LLM de :

1. **percevoir** : recevoir un résumé de la situation du PNJ (qui est là, ce
   qu'il fait, ce qu'on lui a dit, son rôle, son humeur, son planning) ;
2. **décider** : choisir parmi un jeu d'actions autorisées (parler, aller
   quelque part, prendre/déposer un objet, rien faire…) ;
3. **agir** : ces décisions passent par les mêmes actions Rust que le
   comportement scripté, avec les mêmes garde-fous.

Le LLM ne contrôle **jamais** directement le réseau, Horizon ou la base. Il
produit des intentions, validées puis exécutées par le harnais.

## 2. Contraintes existantes à respecter

| Contrainte | Source | Conséquence pour le harnais |
|---|---|---|
| Règle d'inactivité : aucune action ni trame sortante si aucun joueur dans la zone | `README.md` (« Idle rule ») | L'inférence ne se déclenche que si un joueur est proche (`WorldView::has_other_player`). |
| Tick de 200 ms, `await` bloquant sur `run` | `actions/mod.rs`, `TICK_INTERVAL_MS` | **Jamais** d'appel LLM dans le tick. Inférence asynchrone, résultat injecté plus tard. |
| Une action à la fois par PNJ | `ActionTiming`, scheduler | Le harnais produit une *action* ; le scheduler reste maître. |
| Plages horaires | `allowed_actions`, `schedule.rs` | Le LLM ne reçoit que la liste des actions autorisées à l'heure courante. |
| Un PNJ = un utilisateur Keycloak, un WS Horizon | `README.md` | Pas de session LLM partagée avec l'auth : le harnais n'a pas de token. |
| Chat sortant : `player/client_action` action `dialog` | `conversations/greet.rs` | Le texte généré passe par ce même canal. |
| État persistant en PostgreSQL (`npc_events`, `npcs`, …) | `README.md`, `db/` | La mémoire courte et longue du PNJ s'appuie sur ces tables (cf. §6). |

## 3. Architecture proposée

```
            ┌──────────────────────────── service npc (Rust) ─────────────────────────────┐
 Horizon ──▶│ WorldView ──▶ Perception ──▶ Harnais (crate/module `llm`)                    │
  (GORC)    │                               │  1. construire le contexte (prompt + outils) │
            │                               │  2. appeler le backend modèle (async)        │
            │                               │  3. parser + valider la sortie (schéma)      │
            │                               │  4. traduire en Action (ou refuser)          │
            │                               ▼                                              │
            │ Scheduler (tick 200 ms) ◀── file d'intentions (bornée, horodatée) ◀──────────┤
            │      │                                                                       │
            │      ▼                                                                       │
            │ Actions existantes (go_to_place, dialog, depot_*, …)                         │
            └──────────────────────────────────────────────────────────────────────────────┘
                                   │ HTTP / gRPC / socket local
                                   ▼
                    Backend modèle (local ou distant, interchangeable)
```

Composants :

- **Perception** : transforme `WorldView` + `NpcState` en un *état structuré*
  (pas en texte brut) : joueurs proches et distance, dernier message reçu,
  position et lieu, action en cours, horaire, rôle, stock, humeur, sirène de tempête
  du village (lue à chaque tour, `world::alarm`).
- **Contexte** : assemble persona (fiche du PNJ), règles, état, mémoire
  résumée et la liste **fermée** des outils disponibles.
- **Backend** : une interface unique `ModelBackend::complete(request) ->
  Result<Output>` avec plusieurs implémentations (voir §5).
- **Validateur** : rejette tout ce qui ne respecte pas le schéma, cible un
  outil non autorisé, un lieu inconnu, un UUID inexistant, ou un texte trop
  long. Un rejet ne produit jamais d'action : on retombe sur le comportement
  scripté.
- **File d'intentions** : une par PNJ, taille bornée (1 à 2 entrées), avec
  expiration. Une intention périmée (joueur parti) est jetée.
- **Traduction** : chaque outil valide correspond à une `Action` ou à une
  `Conversation` existante. Le harnais n'ajoute pas de nouvelle voie
  d'exécution.

Point d'entrée naturel : `src/actions/conversations/small_talk.rs` (stub
aujourd'hui, « TODO: implement multi-turn small talk ») et un futur `Action`
`llm_turn` de priorité intermédiaire, activable par PNJ dans `npcs.yaml`.

## 4. Contrat d'outils (function calling)

Le modèle ne produit que des appels d'outils au format JSON validé par schéma.
Liste initiale, volontairement courte :

| Outil | Arguments | Traduit en |
|---|---|---|
| `say` | `text` (≤ 140 car.), `to` (uuid du joueur proche) | `Conversation` / `dialog` |
| `go_to_place` | `place_id` (parmi les lieux du PNJ) | `go_to_place` |
| `wait` | `seconds` (1–60) | rien (`ActionTiming`) |
| `request_task` | `task` (liste fermée) | tâche manuelle existante (`manual.rs`) |
| `remember` | `note` (≤ 200 car.) | écriture dans la mémoire (§6) |
| `no_op` | — | rien |

Règles :

- Liste **fermée**, dérivée des actions activées pour ce PNJ *et* autorisées
  à l'heure courante. Un outil absent du contexte n'est pas parsable.
- Un seul appel par tour. Pas de chaîne d'appels en boucle côté harnais.
- Décodage contraint si le backend le permet (grammaire JSON, sorties
  structurées) ; sinon parsing strict + un seul nouvel essai, puis repli.
- Les champs `to` et `place_id` sont vérifiés contre l'état courant
  (`WorldView`, `NpcSpec`), jamais crus sur parole.

## 5. Backends modèle

Interface unique, sélection par configuration (variables d'environnement
comme le reste du service, cf. `config.rs`).

| Option | Avantages | Inconvénients | Usage conseillé |
|---|---|---|---|
| **Local, petit modèle** (≈ 1–8 B paramètres, quantifié, via llama.cpp / Ollama / vLLM sur GPU) | Coût marginal nul, données restent sur l'infra, latence faible si GPU | Qualité limitée, GPU à dédier, versions à gérer | Réponses courtes, décisions simples, par défaut |
| **Local, modèle moyen** (≈ 14–32 B) | Meilleure cohérence | Un GPU par instance de service, coût d'exploitation | Dialogues importants (chefs, marchands) |
| **Distant (API commerciale)** | Qualité maximale, zéro infra | Coût par appel, latence réseau variable, dépendance externe, données sortent du cluster | Option de repli ou PNJ clés |
| **Aucun (scripté)** | Déterministe, zéro risque | Pas d'intelligence | Mode par défaut et repli universel |

Recommandation de départ : **un backend local compatible API OpenAI** (Ollama
ou vLLM expose cette interface), ce qui permet de basculer vers un distant
sans changer le harnais. Le cluster est déjà en Kubernetes : le backend local
peut être un déploiement séparé avec GPU, joignable par service interne.

### Un modèle par PNJ, sur le serveur de son choix (fait, 2026-11-29)

Le serveur par défaut est `LLM_BASE_URL` + `LLM_MODEL`. D'autres serveurs, **nommés**,
se déclarent dans un fichier (`LLM_PROVIDERS`, exemple :
`config/llm-providers.example.yaml`) : adresse, **nom de la variable** qui porte la clé
(jamais la clé), appels simultanés, budget d'un tour. Chaque serveur a sa propre file
d'attente : un PNJ servi en ligne n'attend pas derrière les PNJ servis en local.

Un PNJ choisit son modèle à trois endroits, du plus général au plus précis :

1. son rôle (`config/roles.yaml`, `action_config.llm`) ou sa définition (`llm:`) :
   `provider` et `model` ;
2. pour le client, `config/models.yaml` (`NPC_MODELS`), **par PNJ** (id ou nom) : c'est
   ainsi qu'on donne un autre modèle à un seul des PNJ qu'un client garde pour ses rôles ;
3. sans rien : le serveur et le modèle par défaut.

Un `provider` va toujours avec son `model` (`LLM_MODEL` est celui du serveur par
défaut). Un nom de fournisseur inconnu empêche le client de démarrer ; le service ne
vérifie que la cohérence, car il garde aussi les fiches de PNJ joués par des clients
dont il ne connaît pas les serveurs. Un serveur qui échoue fait retomber ce PNJ, et lui
seul, sur son comportement écrit.

Budget à fixer avant tout test : nombre de PNJ simultanément « actifs »
(joueur à portée), tokens par tour (cible : prompt < 1 500 tokens, sortie
< 100 tokens), tours par minute et par PNJ, plafond global.

## 6. Mémoire

Trois niveaux, du plus court au plus long :

1. **Contexte de tour** : état perçu (§3), jamais persisté.
2. **Fil de conversation** : derniers N échanges avec un joueur donné, en
   mémoire (`NpcState`), vidé après un délai d'inactivité.
3. **Mémoire longue** : notes courtes (`remember`) et résumés, stockés en
   PostgreSQL (nouvelle table, ex. `npc_memories(npc_id, created_at,
   subject_uuid, note, importance)`), relus par pertinence récente plutôt que
   par recherche sémantique au début.

Pas de vecteurs ni de base vectorielle en V1 : la quantité de données par
PNJ reste faible et une table relationnelle suffit.

Les `npc_events` existants restent une trace d'audit ; ils ne servent pas de
mémoire au modèle.

## 7. Persona et configuration

- La fiche du PNJ (rôle, personnalité en 3–5 traits, objectifs, vocabulaire,
  ce qu'il ignore) vient de `config/roles.yaml` (modèle par rôle) et de
  `config/npcs*.yaml` (surcharge par individu).
- Un champ `llm` par PNJ : `enabled`, `backend`, `model`, `max_tokens`,
  `cooldown_ms`. Absent = scripté, donc aucune régression pour les PNJ
  existants.
- Les textes produits restent courts et dans la langue du joueur si elle est
  connue, sinon français (langue du projet).

### Écrire une persona (règle apprise)

Une persona ne doit contenir **aucune phrase entre guillemets à dire** : un petit modèle la
recopie mot pour mot, au premier tour venu (Karl disait « Suivez-moi ! » à chaque joueur qui
passait parce que sa persona citait cette phrase). Décrire le caractère et les situations
(« il emmène les joueurs au garage en leur disant, avec ses mots, de le suivre »), jamais le
texte. Pour la même raison, l'aide des outils ne donne aucun exemple de phrase
(test `no_tool_help_hands_the_model_a_sentence_to_parrot`). À l'arrivée d'un joueur qui n'a
rien dit, le seul outil offert est `say` : un `no_op` offert, le modèle se tait.

## 8. Sécurité et robustesse

- **Injection de prompt** : les messages des joueurs sont du contenu non
  fiable. Ils sont placés dans un champ délimité, jamais dans les instructions
  système. Le validateur (§3) reste la seule barrière réelle : même un modèle
  manipulé ne peut appeler que les outils listés, avec des cibles existantes.
- **Pas de secrets dans le prompt** : ni token Keycloak, ni mot de passe PNJ,
  ni URL interne. Le contexte ne contient que l'état de jeu utile.
- **Filtrage de sortie** : longueur, caractères, liste de termes interdits
  côté serveur (à définir avec le produit).
- **Dégradation** : timeout d'inférence (ex. 2 s), erreur ou file pleine →
  comportement scripté, jamais de blocage du PNJ. Coupe-circuit global
  (variable d'env ou endpoint admin) pour désactiver le LLM sans redéploiement.
- **Idle rule respectée** : aucun appel tant qu'aucun joueur n'est à portée ;
  aucune trame sortante hors des actions déjà prévues.
- **Journalisation** : chaque tour (entrée résumée, sortie brute, décision
  validée/rejetée, latence) dans `npc_events` ou un journal dédié, avec
  rétention (`NPC_EVENTS_RETENTION_DAYS`).

## 9. Observabilité et évaluation

- Métriques : latence p50/p95 par backend, taux de rejet du validateur, taux
  de repli, tokens consommés, tours par PNJ.
- Jeu de tests hors ligne : scénarios figés (état perçu → décision attendue)
  rejoués à chaque changement de modèle ou de prompt.
- Test de non-régression : un PNJ sans `llm` se comporte exactement comme
  avant (les tests existants doivent passer sans modification).

## 10. Plan d'introduction par étapes

1. **Spike hors jeu** : script qui envoie un état figé à un modèle local et
   mesure latence, format de sortie, taux de JSON valide. Sert à choisir le
   modèle, rien n'est branché.
2. **Harnais minimal** : trait `ModelBackend`, un backend (API compatible
   OpenAI), validateur, outils `say` et `no_op` seulement, un PNJ de test
   activé par `npcs.yaml`.
3. **Outils de déplacement et tâches** (`go_to_place`, `request_task`) avec
   vérification d'état.
4. **Mémoire** : table `npc_memories` et outil `remember`.
5. **Déploiement** : backend en Kubernetes (GPU), coupe-circuit, métriques,
   activation par rôle.

Chaque étape est indépendante et réversible par la configuration.

## 11. Questions ouvertes

- Quel matériel GPU est disponible pour le backend local (et sur quel nœud) ?
- Quelle latence acceptable pour une réponse de PNJ (ex. 1 s, 3 s) ?
- Quelle politique de langue et de contenu pour le produit ?
- Les PNJ doivent-ils mémoriser entre sessions de jeu, ou seulement pendant
  la session ?
- Faut-il un backend distant autorisé en production, et si oui quelles
  données peuvent y sortir ?
- Le client Godot doit-il afficher un indicateur « le PNJ réfléchit » ou
  attendre silencieusement ?

## Mode passager

`enter_vehicle` accepte `seat: "driver" | "passenger"` (défaut : le volant). Les sièges candidats
viennent du plan de scène du véhicule (camion : `seat_driver` ↔ `front_l_door`, `seat_passenger` ↔
`front_r_door`), sans les places occupées : si le volant est pris, le PNJ s'assoit à côté, par la
bonne portière. Le prompt indique qui occupe quelle place (« Places du véhicule : … »). Côté
planificateur : `Skill::BoardPassenger` / `Goal::Passenger`. Un PNJ doit avoir `enter_vehicle` dans
ses `tools` pour monter (Karl et Mira ensemble : le premier prend le volant, le second le passage).

### Capacité de base : le véhicule

Monter / conduire est une **capacité générale** de tout PNJ LLM, pas une option à lister : `vehicle: true`
par défaut ajoute `enter_vehicle`, `exit_vehicle`, `start_engine`, `stop_engine`, `drive_to` à `tools`.
Ils restent filtrés par la situation (véhicule en vue, plan faisable, demande du joueur ou objectif).
`vehicle: false` retire la capacité pour un PNJ précis.


## Outils Social / Économie (API joueur)

Un PNJ est un utilisateur Keycloak : ces outils appellent les routes **joueur** de Social et
d'Économie avec son propre token (`player_api.rs`), jamais les routes `/api/internal`. Mêmes règles,
taxes et sanctions que pour un joueur ; aucun passe-droit.

- À lister dans `llm.tools` (`social_status`, `wallet`, `pay`) : rien n'est proposé sinon.
- Proposés **seulement si la phrase les demande** (intentions `status`, `wallet`, `pay` de
  l'interprète), même avec `gate_actions: false`.
- `pay` : `llm.pay_max` (0 par défaut = jamais), destinataire = interlocuteur du tour (le modèle ne le
  choisit pas), un don par minute et par PNJ au plus. Le résultat (fait) est formulé par le modèle.
- Une panne du service est dite telle quelle (« tu n'y arrives pas »), sans détail technique.
- Variables : `SOCIAL_URL`, `ECONOMIE_URL` (sans `/api`). Vides : les outils ne sont jamais proposés.
- Prérequis vérifiés sur le cluster dev : `iss` accepté, pas d'`aud` exigée (`OIDC_AUDIENCE` vide),
  aucun rôle `player` exigé ; le profil Social et le compte `credits` se créent au premier appel.
- Les missions ne passent pas par ces outils : retrait sur place, voir le plan dédié.
