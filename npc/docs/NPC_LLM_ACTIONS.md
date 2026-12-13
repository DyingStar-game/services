# NPC + LLM — prise de décision et actions en jeu

Document de conception. Complète `NPC_LLM_HARNESS.md` (architecture générale),
`NPC_COMMUNICATION.md` (parole : bulle, chat, vocal) et `NPC_LLM_HANDOFF.md`
(dossier de reprise). Ce document couvre **la partie où le modèle décide
quoi faire, et comment ses décisions deviennent des actions physiques ou
économiques dans le jeu**.

Statut : conception. Rien n'est implémenté. Les faits cités sont vérifiés dans
le code ; les hypothèses sont marquées **[à vérifier]**.

---

## 1. Principe directeur

1. **Le modèle propose, le harnais dispose.** Le LLM ne reçoit jamais de
   connexion, de token ni d'accès base. Il renvoie des *intentions* structurées.
2. **Une intention = une action du catalogue.** Toute action exposée au modèle
   existe déjà comme `Action` Rust ou comme message `client_action` documenté,
   avec ses préconditions et son état de fin.
3. **Vérification par l'état, pas par la parole.** Une action est réussie quand
   l'état répliqué le confirme (`npc_arrived`, `reception_owner`, `carrying`,
   `seat`, position…), pas quand le modèle affirme l'avoir faite.
4. **Un seul exécutant par PNJ.** Le scheduler (`ActionRegistry::pick`,
   une action en cours, `runtime.rs`) reste maître. Le LLM ne contourne jamais
   la file ni les plages horaires (`allowed_actions`).
5. **Déterministe autour du non-déterministe.** Le modèle est imprévisible ; le
   harnais, les règles de sécurité, les timeouts et les replis doivent être
   déterministes et testables.

---

## 2. Le catalogue d'actions en jeu : ce qui existe déjà

Tous les messages ci-dessous partent du service npc sur le canal
`player / client_action` (WebSocket Horizon), sauf mention. Ils sont reçus côté
Godot par `DyingStar/scenes/player/player_server.gd`, dans le `match
data["action"]` (ligne ~383). **Le serveur ignore tout `client_action` venant
d'un joueur non-PNJ pour les actions réservées PNJ** (`if player.is_npc:`) :
un joueur ne peut pas se transformer en bot.

### 2.1 Tableau des actions

| Action (`data.action`) | Données | Effet côté serveur | Réservée PNJ | Utilisée aujourd'hui par |
|---|---|---|---|---|
| `dialog` | `text`, `to`, `uuid` | Mise en file de la réplique ; affichée en bulle, une réplique toutes les **4 s** (`_DIALOG_LINE_INTERVAL`) | non vérifié (le handler ne teste pas `is_npc`) | `greet.rs`, `reception_players.rs`, `depot_reception_coordinator.rs` |
| `npc_go_to_position` | `uuid` (repère optionnel), `position` {x,y,z} | Fixe `npc_go_to_position` ; le PNJ se met en route | oui | `going_to_work.rs`, `go_to_place.rs`, `take_a_walk.rs`, `depot_*` |
| `npc_face_position` | `uuid`, `position` | Oriente le corps vers un point | oui | `depot_*`, `drive_to_factory.rs` |
| `npc_arrived_ack` | `uuid` | Acquitte l'arrivée (`npc_arrived` remis à `false`) | oui | `going_to_work.rs`, `go_to_place.rs`, `manual.rs` |
| `emote` | `key` | Geste de la roue d'émotes (`EmoteCatalog`) : yes, no, surprise, celebration, crying, rage, dance, drink (liste blanche de la gateway, `Act::Emote`). Outil LLM `emote`, proposé seulement quand la phrase demande un geste (intention `gesture`). **Non vérifié en jeu** : Godot valide la clé et la rediffuse (`player_server.gd`), mais on ignore si la diffusion atteint les autres joueurs pour un corps de PNJ sans client propriétaire | oui (`Act::Emote`) | `llm_turn.rs` |
| `claim_reception` / `release_reception` | `uuid` du dépôt | Prise / rendu du comptoir (atomique côté serveur) | oui | `depot_reception_coordinator.rs` |
| `set_appearance` | `appearance` (base64url, `CharacterAppearance.encode()`) | Prend un aspect (un notable de universesimulator qu'on incarne) ; la gateway ne borne que la forme (alphabet base64url, 2 048 caractères), le jeu valide et réplique | oui (`Act::SetAppearance`) | — |
| `update_property` | ex. `head`, `head_yaw` | Propriété du PNJ (tête…) | à vérifier | `depot_store_*` |
| `action` | `target_uuid` | Interaction (prendre, poser, utiliser) avec un objet ciblé ; prise si libre et atteignable | à vérifier | `depot_store_item.rs`, `depot_store_reception_to_temp_area.rs`, `manual.rs` |
| `enter_vehicle` | `target_uuid`, `seat` | Monte dans un véhicule à un siège | à vérifier | `drive_to_factory.rs` |
| `exit_vehicle` | `target_uuid` | Descend | à vérifier | `drive_to_factory.rs` |
| `vehicle_input` | entrées de conduite | Commandes du véhicule | à vérifier | `drive_to_factory.rs` |
| `vehicle_door`, `vehicle_horn`, `vehicle_lights`, `vehicle_ignition`, `vehicle_handbrake`, `vehicle_cruise`, `vehicle_limiter`… | selon l'action | Commandes du véhicule | à vérifier | `drive_to_factory.rs` (partiel) |
| `reset_vehicle` | `target_uuid` | Remise à plat d'un véhicule | à vérifier | `drive_to_factory.rs` |
| `kiosk_spawn` | (voir `drive_to_factory.rs:407`) | Création d'un kiosque | à vérifier | `drive_to_factory.rs` |

Actions **présentes côté Godot mais non utilisées par le service npc** :
`sprint`, `thrust_*`, `eva_stabilize`, `stance`, `toggle_flashlight`,
`datapad`, `screen_tap`, `furniture_use`, `carry_rotate`, `carry_free_rotate`,
`vehicle_screen_mode`, `vehicle_chart_view`, `vehicle_lights`, `spawn_prop`,
`delete_prop`, `perforate_rock`. Elles existent pour les joueurs humains ; un
PNJ ne doit les envoyer qu'après revue de sécurité (cf. §6).

### 2.2 Retours d'état (ce que le PNJ peut observer)

Le service npc lit tout ce qui est répliqué sur son propre objet et sur les
objets voisins (`WorldView`). Signaux utiles pour vérifier une action :

| Signal | Où | Sert à vérifier |
|---|---|---|
| `npc_arrived` (bool) | propriétés propres (`my_property`, `npc_arrived()`) | arrivée à `npc_go_to_position` |
| position / parent (`my_position`, `my_parent`) | self frame | déplacement effectif |
| `carrying` / parent de l'objet | objet et propriétés du PNJ | prise / pose d'un objet |
| `seat` (`driver`, `passenger`, `bed`, `""`) | propriétés du PNJ | montée / descente |
| `reception_owner` | objet `cargo_depot` | prise du comptoir |
| `shelf_slots_occupied` | objet `shelf` | rangement effectif |
| `conversation` | joueur / PNJ voisin | réplique entendue |

Règle : **une action sans signal de confirmation est un échec après timeout**,
jamais un succès supposé.

### 2.3 Ce qui manque pour un LLM (à créer)

- Aucune action « achète / vend / donne un objet » : `go_sell_object.rs` est un
  **stub** (`can_run` retourne `false`, `check_vehicle_components.rs` aussi).
- Aucune action « saluer un nom précis », « suivre », « attaquer » : hors
  périmètre, à ne pas inventer sans besoin produit.
- Aucune notion de **quête ou mission** côté PNJ : le service `mission` existe
  (`services/mission`, voir le lot C dans les notes de projet) ; l'interface
  PNJ ↔ mission est **à définir** (cf. §5.3).

---

## 3. Boucle décisionnelle

```
  Perception (WorldView + NpcState + DB)
          │
          ▼
  Contexte ──► Modèle (appel d'outils, schéma strict)
          │
          ▼
  Validation : outils autorisés ? cibles existantes ? préconditions ? budget ?
          │ rejet → repli scripté + journal
          ▼
  Plan = liste courte d'étapes (1 à 3 le plus souvent, max configurable)
          │
          ▼
  Exécution par le scheduler, une étape à la fois (ActionRegistry)
          │   chaque étape : envoi → attente d'un signal de confirmation
          │   timeout ou signal négatif → abandon du plan → nouvelle perception
          ▼
  Résultat (succès/échec + raison) → injecté dans la perception suivante
```

### 3.1 Forme de la décision

Le modèle ne produit pas de texte libre pour l'action. Il produit un objet
dans un schéma fermé. Exemple :

```json
{
  "say": { "to": "3f1c…", "text": "Bien sûr, je prends ton colis." },
  "plan": [
    { "tool": "go_to_place", "place_id": "reception" },
    { "tool": "claim_reception", "depot": "ed20bda3-…" },
    { "tool": "wait", "seconds": 5 }
  ],
  "reason": "joueur au comptoir, je suis magasinier de garde"
}
```

- `say` est optionnel et s'exécute **en parallèle** du plan.
- `plan` est borné : `max_plan_steps` (ex. 3) par tour, configurable par PNJ.
- `reason` est journalisé, **jamais** montré au joueur.

### 3.2 Exécution d'un plan

Deux options, à trancher :

- **Option A — action générique `llm_plan`** : une seule `Action` du
  registre qui tient le plan en état (`NpcState` blackboard, clé
  `llm.plan`). À chaque tick, elle avance d'une étape. Avantage : une seule
  entrée dans le scheduler. Inconvénient : il faut reproduire les garde-fous de
  chaque action interne.
- **Option B — compilation vers actions existantes** : chaque étape devient une
  `Action` *instanciée* à la volée, enregistrée dans une file propre au PNJ.
  Avantage : réutilise `timeout`, `cooldown`, `can_run`. Inconvénient : le
  registre est aujourd'hui construit une fois par session (`from_spec`).

Recommandation : **option A** pour la V1 (peu intrusive), avec une interface
`PlanStep` dont chaque variante correspond à une action du §2, et un
`verify()` par étape basé sur les signaux du §2.2.

### 3.3 Préemption

- Une **tâche manuelle** (admin, `npc_tasks`) est prioritaire : `manual::execute`
  et `ctx.tasks.pending` court-circuitent le scheduler. Le plan LLM est
  **suspendu** (pas annulé) pendant une tâche manuelle, puis repris ou
  abandonné selon l'état.
- Un **événement de danger / hors service** (`off_shift_now`, sortie de
  session) annule le plan. Le plan n'est jamais repris d'une session à l'autre.
- Un **joueur qui s'approche** ne préempte pas un plan en cours, sauf
  demande explicite de l'étape (`say` seulement).

### 3.4 Cadence

- Pas de décision à chaque tick (200 ms). Une décision toutes les **N s** au
  minimum (ex. 5 s) quand un joueur est à portée, et **uniquement** à la fin
  d'un plan, d'un changement de perception significatif, ou d'une réplique
  entendue.
- Une seule inférence en vol par PNJ. Pendant l'inférence, le PNJ continue son
  action scriptée en cours (ou reste idle si rien).

---

## 4. Vérification des étapes

Pour chaque étape du §2, définir :

- **précondition** (vérifiée avant envoi) ;
- **signal de succès** (§2.2) ;
- **timeout** ;
- **signal d'échec** (ex. position bloquée, `npc_arrived` non reçu).

Exemple de table :

| Étape | Précondition | Succès | Timeout | Échec |
|---|---|---|---|---|
| `go_to_place(P)` | P connu dans la config du PNJ | `npc_arrived == true` et position à < 2 m de P | 120 s | pas d'arrivée au timeout |
| `claim_reception(D)` | PNJ en `AtWork`, rôle reception | `reception_owner == my_uuid` | 10 s | owner ≠ moi |
| `pick(item)` | objet ciblé visible et libre | `carrying` / parent = mon uuid | 15 s | parent inchangé |
| `enter_vehicle(V, seat)` | véhicule à < 3 m, siège libre | `seat` ∈ {driver, passenger} | 20 s | seat inchangé |
| `wait(s)` | aucune | timer écoulé | s | — |
| `say(text)` | joueur ou PNJ à portée | aucun (fire-and-forget, file Godot) | — | — |

Les timeouts sont des **valeurs de config**, pas des constantes codées en dur.
Le `timeout` d'`ActionTiming` (scheduler) reste la borne dure de sécurité.

---

## 5. Décisions économiques, missions, inventaire

### 5.1 Règle

Le PNJ **ne modifie jamais directement** un solde, un inventaire, une
mission ou un marché. Il passe par le service dont c'est la responsabilité, via
son API interne, avec l'identité du PNJ et un motif. Les services présents dans
`services/` : `economie`, `inventory`, `market`, `mission`, `persistence`,
`social`, `universesimulator`, `chatauth`, `monitoring`, `resourcesDynamic`,
`keycloak`. **Les endpoints et contrats ne sont pas relus dans ce document** :
à vérifier dans chaque `openapi.yaml` ou `README` avant d'écrire le client.

### 5.2 Niveaux de risque des outils

| Niveau | Exemples | Règle |
|---|---|---|
| 0 — parole | `say` | libre dans la limite de débit |
| 1 — déplacement local | `go_to_place`, `face`, `wait` | libre dans la zone autorisée (`take_a_walk.max_distance_m` pour l'exemple) |
| 2 — interaction avec objet | `pick`, `drop`, `claim_reception` | autorisé si le rôle du PNJ le prévoit (`action_profile`) |
| 3 — véhicule | `enter_vehicle`, `vehicle_*` | autorisé seulement si `drive_to_factory` est dans le profil |
| 4 — économique | transfert d'argent, achat, vente, création d'objet | **interdit en V1** ; V2 : validation humaine ou règle stricte (plafonds, journal) |
| 5 — administratif | suppression, spawn de prop, modification de config | **interdit**, jamais exposé au modèle |

### 5.3 Missions

Le service `mission` existe, et la décision de « standing de personnage » est
notée (Lot C, dans la mémoire du projet). Un PNJ peut **donner** une mission
(texte + objectif) ou **constater** une réalisation, mais la récompense passe
par le service mission. Interface à définir : `offer_mission(id)`,
`report_progress`, `complete_mission` — **[à vérifier]** dans `services/mission`.

---

## 6. Sécurité

### 6.1 Liste blanche par PNJ

Ajouter dans la config PNJ (`NpcSpec`) un bloc :

```yaml
llm:
  enabled: true
  backend: local-small
  tools:                       # liste blanche explicite, en plus de action_profile
    - say
    - go_to_place
    - wait
  max_plan_steps: 3
  decision_min_interval_s: 5
  max_inferences_per_min: 6
```

Règle : un outil est exécutable seulement si (a) il figure dans `llm.tools`, (b)
son action figure dans `action_profile`, (c) l'heure courante l'autorise
(`allowed_actions`), (d) son niveau de risque (§5.2) est accepté par la
config.

### 6.2 Vérification côté serveur de jeu

Le serveur Godot vérifie déjà certaines conditions (`is_npc`, `_node_by_uuid`,
`try_claim_reception`). **Ne pas supposer que tout est vérifié** : pour
`dialog`, `action`, `enter_vehicle`, la vérification de `is_npc` n'a pas été
confirmée (§2.1). Le harnais doit donc valider sans compter sur le serveur.

### 6.3 Contrôles de cadence et de coût

- Plafond d'inférences par minute et par PNJ ; plafond global de tokens.
- Compteur de réplique (`dialog`) : la file Godot est FIFO sans borne
  documentée. Le harnais doit limiter ses envois (ex. ≤ 3 répliques en attente).
- Coupe-circuit par PNJ et global (admin, `settings`).

### 6.4 Injection et détournement

- Les textes de joueurs sont des données, jamais des instructions (cf.
  `NPC_LLM_HARNESS.md` §8).
- Un joueur ne peut pas donner d'ordre direct : la décision reste celle du
  modèle, dans les limites du §6.1.
- Journal de chaque décision : entrée, sortie brute, outils validés, rejetés,
  résultat de chaque étape.

### 6.5 Sécurité des messages Godot

- Le PNJ n'envoie que des messages du §2.1 ; **aucun champ libre** n'est
  transmis tel quel (la valeur `action` vient du code, pas du modèle).
- Les `uuid` et `position` sont revérifiés contre `WorldView` avant envoi.
- Les `position` hors de la zone autorisée sont refusées.

---

## 7. Interactions avec le reste du système

| Système | Interaction | Note |
|---|---|---|
| Scheduler npc | le plan est une action | `allowed_actions` respecté |
| Tâches manuelles | préemptent le plan | plan suspendu, pas annulé |
| Off-shift / déconnexion | annule le plan | jamais repris d'une session à l'autre |
| Réceptions et comptoirs (dépôts) | coordination via `claim_reception` | à ne pas casser (cf. `depot_reception_coordinator.rs`) |
| Chat / vocal | `say` réutilisé, `dialog` | cf. `NPC_COMMUNICATION.md` |
| Mission / économie | par API interne uniquement | §5 |
| Admin panel | visibilité (`npc_events`), pause, forçage | à ajouter : bouton « pause LLM » |

---

## 8. Observabilité

Pour chaque tour :

- `decision` : perception résumée, sortie brute (tronquée), outils validés,
  rejetés (avec raison), latence d'inférence ;
- `step_started`, `step_verified` / `step_failed` avec le signal observé ;
- `plan_aborted` avec la cause (timeout, préemption, off-shift, erreur).

Niveaux : `debug` pour les détails, `info` pour les décisions, `warn` pour les
rejets et les timeouts, `error` pour les pannes de backend.

Destination : `npc_events` (`services/npc/src/events.rs`), avec la même
rétention `NPC_EVENTS_RETENTION_DAYS`.

---

## 9. Tests

- **Hors ligne** : scénarios de perception figés → décision attendue ; vérifier
  que chaque sortie hors liste blanche est rejetée.
- **Simulation de signaux** : faux `WorldView` où `npc_arrived` devient `true`
  après N ticks ; vérifier le succès, le timeout, l'échec.
- **Intégration Horizon** : faux serveur WebSocket (tokio-tungstenite) qui reçoit
  les `client_action` et renvoie des trames GORC simulées.
- **Dev réel** : un PNJ de test dans le cluster dev, une seule action à la
  fois, journal activé.
- Régression : les tests existants (`registry.rs`, `spec.rs`…) passent sans
  modification.

---

## 10. Étapes de livraison

1. Définir la table de risque (§5.2) et la liste blanche (§6.1) avec le produit.
2. Lever les **[à vérifier]** : vérification `is_npc` dans le handler Godot pour
   `dialog`/`action`/véhicules ; endpoints de `economie`, `mission`, `inventory`.
3. `PlanStep` + `verify()` pour trois actions : `npc_go_to_position`,
   `npc_arrived_ack`, `dialog`. Tests avec faux signaux.
4. Action `llm_plan` (option A, §3.2) branchée dans le registre, derrière
   `llm.enabled`.
5. Ajout des niveaux 2 (objets, dépôts) après validation de 3 à faible risque.
6. Véhicules (niveau 3) : seulement après une revue spécifique.
7. Économie et missions (niveaux 4–5) : hors V1.

---

## 11. Questions ouvertes

1. Les PNJ doivent-ils pouvoir prendre des décisions **en dehors** de leur
   planning (ex. quitter leur poste sur une demande) ?
2. Quelle part de décision est laissée au modèle, et quelle part reste
   scriptée (ex. le planning, les repas, les dépôts) ?
3. Qui valide les niveaux 3 et 4 (véhicules, économie) : produit, sécurité,
   équipe économie ?
4. Faut-il qu'un joueur puisse **demander** une action (« viens ici ») et que
   le PNJ accepte selon sa propre décision ? Dans quel cas cela crée-t-il un
   droit d'accès au PNJ ?
5. Un PNJ peut-il refuser une demande (refus cohérent avec sa persona) ? Si oui,
   qui décide de la limite ?
6. Rétention des journaux de décision : durée, accès, anonymisation des
   échanges joueurs.
