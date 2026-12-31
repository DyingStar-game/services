# NPC — feuille de route : vers des comportements de « monde vivant »

Statut : **à faire** (rédigé le 2026-11-22, révisé le 2026-11-25 : navmesh côté
Godot ; d'après l'état de la branche `feat/npc-llm-harness`). Complète `NPC_LLM_HARNESS.md` (ce qui existe) : ce
document liste ce qui manque pour se rapprocher d'un monde à la GTA.

## 1. État des lieux (constat)

| Brique | État | Où |
|---|---|---|
| Emplois du temps (jour/nuit, travail, maison) | Présent | `schedule.rs`, `clock.rs` |
| Arbitrage des comportements | Simple : couches `Goal` > `Routine` > `Ambient`, puis priorité numérique | `actions/registry.rs` |
| Planification d'objectifs (GOAP) | **Prototype**, chaîne véhicule seulement | `planning/mod.rs` |
| Conduite / trafic | Présent (graphe routier, trafic, obstacles, tout-terrain) | `actions/driving/`, `world_data/road_graph.rs` |
| Déplacement à pied | Ordre `npc_go_to_position` (destination seule) ; **le navmesh et le calcul d'itinéraire sont côté Godot**. Côté service : points tirés au hasard sans garantie d'atteignabilité, pas de retour d'échec (seulement un chien de garde de 120 s) | `actions/trip.rs`, `take_a_walk.rs` |
| Perception | Basique : rayon d'écoute 15 m, données répliquées | `llm/perception.rs`, `world/view.rs` |
| Besoins, émotions, relations PNJ↔PNJ | **Absent** (mémoire de notes et réputation Social seulement) | — |
| Réactions aux événements du monde | **Absent** | — |
| Dialogue | Point fort : LLM local, outils fermés, validation, mémoire | `llm/`, `actions/llm_turn.rs` |

Coût actuel d'un nouveau comportement : une action de 300 à 1 800 lignes
(`depot_store_item.rs` 1 523, `llm_turn.rs` 3 523). C'est le principal frein.

## 2. Chantiers (par ordre de rentabilité)

### Lot A — Généraliser le GOAP (priorité 1)
- **But** : exprimer dépôt, travail, promenade en compétences + faits typés,
  au lieu d'une action géante par métier.
- **Pistes** : étendre `Fact` / `Skill` / `Goal` dans `planning/` ; migrer
  d'abord `going_to_work` et `take_a_walk` (petits), puis la chaîne dépôt
  (`depot_*`), en gardant les actions existantes comme implémentation des
  compétences.
- **Critère de réussite** : une nouvelle chaîne se déclare sans toucher au
  planificateur ni au prompt ; test de propriété « tout plan rejoué atteint
  son but » étendu aux nouveaux faits.
- **Risque** : régression des PNJ magasiniers (élection de rôle, `reception_owner`).
  Migrer derrière un drapeau par PNJ.

### Lot B — Déplacements piétons : contrat avec Godot (priorité 2)
- **Principe** : le **navmesh est côté Godot** (itinéraire, évitement,
  accrochage au maillage). Le service **ne calcule aucun chemin** et n'importe
  aucune donnée de navigation : il envoie une destination
  (`npc_go_to_position`) et attend le résultat. Pas de graphe piéton à
  construire ici, à la différence de `road_graph` pour les véhicules.
- **But** : que le service tire des destinations pertinentes et réagisse
  proprement quand Godot ne peut pas y mener le PNJ.
- **Pistes (côté service uniquement)** :
  - **Retour d'échec** : définir avec l'équipe Godot un message explicite
    quand la destination est inatteignable ou que le PNJ est bloqué
    (`npc_unreachable` / `npc_stuck`, avec raison), en plus de `npc_arrived`.
    Le chien de garde `TripWatch` (120 s) devient un filet de sécurité, plus le
    seul signal.
  - **Réaction à l'échec** : `take_a_walk` retire un autre point (borne de
    tentatives, puis pause) ; `go_to_place` / `going_to_work` journalisent un
    `npc_event` et retombent sur une couche inférieure au lieu de rester
    immobiles ; en cas d'échec répété, signaler aux modérateurs.
  - **Tirage des points** : conserver `random_point_around` (disque + laisse
    `max_distance_m`) ; Godot **accroche le point au navmesh le plus proche**.
    Si un point hors maillage est refusé, le service retente (voir ci-dessus).
  - **Option** : requête « point aléatoire atteignable dans un rayon »
    exposée par Godot, si le tirage à l'aveugle donne trop d'échecs (à mesurer
    d'abord via les `npc_events`).
- **À décider avec l'équipe Godot** : format et nom des messages d'échec ;
  tolérance d'arrivée (rayon) ; qui gère les changements de zone / de
  référentiel (`uuid` d'ancrage) pendant un trajet ; comportement si le navmesh
  d'une zone n'est pas encore chargé.
- **Critère de réussite** : plus aucun PNJ figé sans trace après un ordre de
  déplacement ; tests unitaires avec un Godot simulé qui répond
  `arrived` / `unreachable` / silence.
- **Hors périmètre** : tout calcul d'itinéraire, de collision ou de
  navmesh côté Rust.

### Lot C — Besoins des PNJ (priorité 3)
- **But** : faim, fatigue, social… qui nourrissent les objectifs ; le planning
  devient une contrainte, plus le seul pilote.
- **Pistes** : état de besoins dans `NpcState` (blackboard), dérive dans le
  temps, objectifs GOAP générés quand un seuil est franchi.
- **Dépend de** : Lot A.

### Lot D — Événements du monde + perception réaliste (priorité 4)
- **But** : réagir à un accident, un joueur agressif, un véhicule volé.
- **Pistes** : bus d'événements dérivé de `WorldView::apply` (`WorldEvent`
  existe déjà) ; perception avec ligne de vue / portée par type de stimulus ;
  réaction = objectif `Goal` injecté dans l'arbitrage.
- **Dépend de** : Lot A pour exprimer la réaction (fuir, alerter, aider).
- **Fait (2026-12-26)** : la sirène de tempête (perception, abri, dialogues, modèle) ; voir `NPC_CERVEAU.md` §3 bis A.
- **À décider** :
  - *véhicule qui arrive vite* : le corps du PNJ ne s'écarte pas. Conseil : l'esquive dans le serveur de jeu
    (`player_server.gd`, détour qui garde la destination), avec la même fonction que la foule. Depuis le client, l'ordre
    peut attendre plus d'une seconde (vue à 5 Hz, puis jusqu'à 1 s avant le calcul du chemin) ;
  - *klaxon* : reçu par la gateway, pas transmis ;
  - *densité de la foule* : le jeu ne la publie pas ; au besoin, un seul nombre par village suffirait ;
  - *courir vers l'abri* : une allure dans l'ordre de marche, côté jeu, puis gateway, puis client.

### Lot E — Relations entre PNJ (priorité 5, optionnel)
- Mémoire sociale PNJ↔PNJ, routines partagées (repas, discussions).
- Garde-fou anti-boucle LLM entre PNJ déjà en place (`NPC_REPLY_BUDGET`) :
  à conserver.

### Lot F — Au-delà du GOAP, côté client (plus tard)
- **But** : s'approcher d'un monde « à la GTA ». Le GOAP seul n'y suffira pas : il
  compose bien une suite d'étapes vers **un** but, mais ne dit ni quel but choisir,
  ni comment réagir dans l'instant, ni comment coordonner une foule ; son coût croît
  avec le nombre de faits et de compétences. Il n'y a pas de standard AAA unique :
  on y combine plusieurs techniques. Le détail de celles de GTA n'est pas public ;
  on vise le résultat, pas une copie.
- **Cible, par couches** :
  1. **Utility AI** : choisir le but (besoins du Lot C, personnalité, moment) ;
  2. **HTN ou GOAP** : décomposer ce but ; l'HTN pour les routines écrites par un
     créateur (Studio, niveau 2), le GOAP pour l'imprévu ;
  3. **Arbres de comportement** : exécuter et réagir (fuir, s'arrêter, répondre) ;
  4. **Smart objects** : un banc, un bar, un véhicule annoncent ce qu'on peut y
     faire, plutôt que de le coder dans chaque PNJ ;
  5. **Metteur en scène** côté serveur : densité, variété, scènes de groupe, niveau
     de détail de l'IA selon la distance aux joueurs.
- **Où** : 1 à 3 dans `npc-client` (le même code servant les PNJ hébergés) ;
  4 annoncé par le jeu et transmis dans la perception ; 5 côté service.
- **Le LLM** reste au dialogue et aux décisions rares, pas dans ces boucles.
- **Dépend de** : Lots A, C et D. Commencer par un prototype Utility AI devant le
  GOAP actuel, mesuré sur les mêmes scènes.

## 3. Principes à garder

- Le LLM reste réservé au **dialogue et aux décisions de haut niveau** (liste
  d'outils fermée, validation), pas au contrôle continu.
- Les comportements autonomes (besoins, navigation, réactions) restent
  **déterministes et testables** sans modèle.
- Un seul emplacement d'action par PNJ ; l'arbitrage par couches reste la
  règle (`Goal` > `Routine` > `Ambient`).
- Tout nouveau comportement émet des `npc_events` pour être diagnostiquable
  depuis `GET /npcs/{id}/events`.

## 4. Premières étapes concrètes

1. Lire `planning/mod.rs` et lister les faits / compétences à ajouter pour
   `take_a_walk` et `going_to_work`.
2. Prototyper la migration de `take_a_walk` en compétence GOAP, derrière un
   drapeau par PNJ, avec test de propriété.
3. Spécifier avec l'équipe Godot le message d'échec de déplacement
   (`npc_unreachable` / `npc_stuck`) puis gérer ce retour dans `trip.rs` et
   `take_a_walk` (Lot B) — aucune donnée de navigation à importer.
