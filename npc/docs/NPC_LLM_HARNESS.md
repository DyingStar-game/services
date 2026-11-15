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

Un ordre « arrête / stop / ne bouge plus » est aussi un **réflexe** : il coupe le
trajet et le suivi sans passer par le modèle ni attendre les délais de politesse.
Assis, le serveur donne au PNJ une position locale au véhicule mais laisse son
`parent_id` : le véhicule est donc déduit de la table `seats`
(`WorldView::seated_vehicle`). Au volant, `drive_to` réutilise tout le pilotage de `drive_to_factory` (route, circulation, obstacles, stationnement) ; seul le départ du garage est remplacé par un départ d'où se trouve le camion. Pendant la conduite le PNJ n'écoute que l'ordre d'arrêt (frein + frein à main) ; il ne discute pas. Camion uniquement (plan de scène `truck.tscn`) et villages d'usines uniquement. Les outils d'action ne sont proposés que si la phrase les demande (`llm.gate_actions`, vrai par défaut ; à couper pour un modèle plus gros).

### Orientation

Le PNJ connaît sa position sur la carte (`config/world/<planète>/poi.json`) et
reçoit des lieux réels : repères en vue (garage = `vehicle_lift`, dépôts, mine,
village) et lieux de la carte à moins de 4 km, avec distance et direction.
`maison` est toujours le dernier de la liste, décrit comme un domicile. Les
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
  position et lieu, action en cours, horaire, rôle, stock, humeur.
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
