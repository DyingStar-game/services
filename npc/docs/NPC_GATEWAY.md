# NPC Gateway — portail de modération des PNJ (conception)

Statut : **phases 1 à 4 implémentées** (`src/gateway/`, `src/admin/moderation.rs`,
migrations `0003` à `0006`), au 2026-11-25.

> **Décision du 2026-11-25, qui remplace ce qui la contredit ci-dessous
> (notamment §1, §3, §4, §8).** Les actions d'un PNJ distant **passent par la
> gateway** :
> - la gateway tient la session Horizon et le jeton du PNJ ; le client n'a qu'un
>   **jeton de gateway** (`/api/admin/gateway-tokens`, admin, clé affichée une fois,
>   renouvelable, révocable), inutilisable ailleurs ;
> - **les PNJ sont déclarés par les clients** (décision du 2026-11-29, protocole 7) :
>   un jeton tient **jusqu'à `maxNpcs`** PNJ (1 à 500 ; 5000 pour le client du cluster), que son client crée sur le
>   canal de gestion (`Hello` sans PNJ : la liste, puis `Declare`, `Release`,
>   `Export`, `Claim`). Une liste trop grosse pour un message (256 Kio, un millier de
>   PNJ) arrive en plusieurs, `more` annonçant la suite ; un client qui n'annonce pas
>   la capacité `roster_pages` est alors refusé. La gateway ne garde d'un PNJ que son compte (id, login, mot
>   de passe chiffré), son nom, sa planète, son jeton et sa modération ; son nom est
>   celui que choisit le client (lettres, unique) ou généré. Le client décide quand
>   ses PNJ jouent ; l'admin garde l'interrupteur global et la modération.
>   **Céder un PNJ** à un autre client : son client l'exporte (code valable 15 min,
>   gardé en mémoire), l'autre le réclame dans sa propre limite ; la gateway ne fait
>   que changer son jeton, ses données (mémoire, besoins, promesses) passent de
>   client à client (`npc-client export` / `import`). Supprimer un jeton supprime
>   ses PNJ. Un canal par PNJ ;
> - le client envoie des **actes typés** (`say`, `go_to`, `face`, `ack_arrived`),
>   bornés, limités en débit et vérifiés contre ce que le PNJ perçoit ; aucun
>   message de jeu brut n'est possible ;
> - les **véhicules** sont des compétences que la gateway exécute (`enter`, `exit`,
>   `engine`, `drive`, `brake`), une à la fois, annulables, accordées par le jeton
>   (`vehicles`) ; une conduite coupée (annulation, modération, client
>   perdu) freine le véhicule ;
> - il reçoit une **perception filtrée**, **la même pour tous les clients** (celui
>   du cluster compris) : personnes à moins de 60 m et leurs repères ; véhicules à
>   moins de 200 m s'ils sont accordés ; **structures** à moins de 1,5 km — bâtiments,
>   dépôts, mine, village — envoyées une fois, avec leur scène, leur nom et leur
>   empreinte au sol, et, **à portée (60 m)**, leurs propriétés de jeu (zones et
>   emplacements du dépôt, réception, contenu d'une caisse, ce qu'une borne fait
>   apparaître), comme un joueur sur place ; jamais le mobilier urbain ; en
>   différences à 5 Hz ;
> - avec le village vient sa **sirène de tempête** (`alarm` : `off`, `warning`, `during`, 2026-12-26). Le village où
>   se trouve le PNJ est toujours envoyé (jusqu'à son rayon + 300 m), avant les bâtiments. Un client plus ancien ignore la
>   propriété ; derrière une gateway plus ancienne, un client récent n'entend pas de sirène ;
> - **services du jeu** (Social, Économie, Inventaire, Marché, Missions) : la gateway
>   appelle les **routes de joueur** avec le compte du PNJ, sur une liste fermée
>   (`gateway/services.rs`), selon les droits du jeton (`services`, lecture ou écriture
>   par service ; tout pour le jeton du client du cluster), 4 appels à la fois au plus, réponses
>   bornées ; les écritures sont tracées (route seule), rien n'est gardé. Les jetons des
>   PNJ (`npc-login`) doivent porter les audiences de ces API
>   (`deploy/kubernetes/keycloak-npc-audiences.patch`) ;
> - il reçoit l'**heure planétaire** (`clock`, protocole 5) ; ce qu'il en fait
>   (emploi du temps) est son affaire ;
> - silence, déplacement et expulsion sont appliqués par la gateway : un client
>   modifié ne peut pas les ignorer ;
> - le service ne joue aucun PNJ ; le projet fait tourner un client dans le cluster
>   (`deploy/kubernetes`), avec un jeton comme les autres dont la clé est posée au
>   démarrage (`GATEWAY_CLUSTER_KEY`) ;
> - transports : WebSocket, ou **WebTransport (HTTP/3)** si `GATEWAY_WT_BIND` est
>   défini ; les positions y vont en datagrammes, répétées de façon fiable toutes
>   les 2 s. Certificat : `GATEWAY_WT_CERT` / `GATEWAY_WT_KEY`.
>
> - déploiement : seul le chemin exact `/gateway/control` est exposé (l'API admin
>   partage le port HTTP, jamais de NodePort dessus) ; WebTransport a son propre
>   Service UDP ; le certificat renouvelé est relu toutes les 10 min.
>
> En attente du correctif navmesh / collisions de bâtiments côté Godot : trajet routier
> complet (camion coincé en sortie de M0001) et marche jusqu'au kiosque. Pas de
> contournement ici.
>
> Reste : appliquer le chart (dépôt `kubernetes`), propriétaire
> d'un PNJ (Keycloak) au lieu d'un jeton remis par un admin, phases 0 et 5,
> publication de l'image client, mesure WebTransport / WebSocket avec
> pertes réseau, répartition de la gateway sur plusieurs instances.

Choix faits sur §16 : le silence survit au redémarrage (en base) ; un PNJ à bord
d'un véhicule refuse un déplacement, `stop` le freine ; 1 h au plus pour un
modérateur ; module interne au service ; audit dans `moderation_audit`, non purgé.
`Override` n'est pas une valeur de `Layer` : le runtime donne l'emplacement d'action
à l'ordre et avorte l'action en cours. Révision 4 du 2026-11-22
(branche `feat/npc-llm-harness`). Complète `NPC_LLM_HARNESS.md`,
`NPC_ROADMAP_COMPORTEMENTS.md` et `NPC_CLIENT.md`.

> **Rôle de la gateway.** C'est un **portail** par lequel les **modérateurs et
> admins interviennent sur un PNJ** : l'observer, le **faire taire**, le
> **déplacer**, et le sanctionner en cas d'abus. Elle n'émet ni identité ni
> jeton de jeu et ne se trouve pas sur le chemin des actions normales d'un
> PNJ. Elle vaut pour **tout PNJ**, qu'il tourne dans le service `npc` ou sur
> un client externe.
>
> **Hors périmètre pour l'instant : agir *à la place* du PNJ** (parler par sa
> voix, le conduire en direct). Voir §12.
>
> **Contexte.** Un PNJ à cerveau distant est, pour le serveur de jeu, **un
> joueur** : il se connecte à Horizon avec un **client dédié fourni par le
> projet** (`NPC_CLIENT.md`), et les contrôles qui s'appliquent aux joueurs
> s'appliquent à lui (§3).

Périmètre : architecture, contrats, sécurité, phasage. Pas de code. Questions
ouvertes en §14.

---

## 1. Objectifs et non-objectifs

### Objectifs

1. **Observer** un PNJ (ce qu'il voit, dit, fait, décide).
2. **Faire taire** un PNJ, pour une durée ou jusqu'à levée.
3. **Déplacer** un PNJ : l'envoyer à un lieu ou à une position, le faire
   rentrer, l'arrêter.
4. **Sanctionner** en cas d'abus : expulsion, quarantaine, interdiction d'un
   client ou d'un propriétaire.
5. **Tracer** : toute intervention est journalisée et attribuée.

### Non-objectifs

- Ne **pas** agir à la place du PNJ (parler en son nom, conduire en direct).
- Ne **pas** émettre d'identité, de token Keycloak ni de bail de PNJ.
- Ne **pas** devenir un composant de sécurité de jeu : les règles (vitesse,
  débit, transferts…) restent appliquées par Horizon et les services.
- Ne **pas** faire passer les décisions courantes d'un PNJ par la gateway.

---

## 2. Contexte produit (hors périmètre, rappelé pour la cohérence)

- **Mode A — hébergé** : le PNJ tourne dans le service `npc`, défini par
  persona + contexte + outils cochés.
- **Mode B — client dédié** : le PNJ tourne chez le joueur avec le client
  Rust fourni et son propre modèle ; il décharge le serveur. Sa **mémoire reste
  locale** (le serveur n'en héberge pas) et se lit via le SDK (`NPC_CLIENT.md`
  §4.5).
- **Financement** : emplacements, crédits de calcul, paliers. Garde-fou de
  jeu : **aucune valeur économique pour un PNJ de joueur au départ**.
- Les PNJ de joueurs sont **marqués** (`is_npc` existant + `player_owned`).
- Questions juridiques à instruire avant ouverture publique : CGU, contenu
  écrit par un joueur, RGPD, fiscalité, protection des mineurs.

---

## 3. Modèle de confiance

Le client dédié **n'est pas** une frontière de sécurité : n'importe qui peut en
écrire un autre qui parle le même protocole. Le serveur ne lui délègue donc
**rien**, comme pour un client joueur.

Conséquences :

- les ordres de la gateway à un client sont **coopératifs** ;
- un client qui les ignore est traité **comme un joueur qui ignore une
  sanction** : silence imposé et expulsion **côté serveur** ;
- la gateway ne réimplémente pas les contrôles joueurs ;
- **règle de conformité** : un compte de PNJ de joueur doit maintenir un canal
  de contrôle actif (§8). Sans canal après un court délai de grâce, il est mis
  au silence puis expulsé. C'est ce qui rend le client dédié (ou un client
  tiers conforme au protocole public du SDK) **nécessaire** pour qu'un PNJ de
  joueur reste en jeu : sans lui, aucune intervention de modération n'est
  possible.

> **À vérifier avec l'équipe Horizon / Social / Économie** (dépôts que je n'ai
> pas lus) : **mute d'un joueur dans le chat** (c'est ce qui rend « faire
> taire » non contournable pour un PNJ distant), expulsion d'une session par
> identifiant, validation des déplacements, nombre de sessions autorisées par
> identifiant. Ce qui manque pour les joueurs manquera aussi pour les PNJ.

---

## 4. Architecture

```
 Modérateur / admin
        │  JWT Keycloak (rôles modération / admin, déjà utilisés par /api/admin)
        ▼
┌─────────────────────────────────────────────┐
│ Portail (NPC Gateway)                       │
│  • autorisation par rôle                    │
│  • registre : PNJ en ligne, local ou distant│
│  • ordres : taire / déplacer / sanctions    │
│  • audit de chaque intervention             │
└───────┬───────────────────────┬─────────────┘
        │ PNJ local             │ PNJ distant (client dédié)
        ▼                       ▼
┌──────────────────┐   ┌────────────────────────────┐
│ NpcManager       │   │ canal de contrôle (wss)    │
│ → runtime du PNJ │   │ gateway ◄──► npc-client    │
│ (muet + ordre de │   │ (ordres coopératifs)       │
│  déplacement)    │   └──────────────┬─────────────┘
└────────┬─────────┘                  │ non coopératif ou sanction :
         ▼                            ▼ mute chat + expulsion côté serveur
      Horizon  ◄──── session de jeu ──┘
```

- **PNJ local** : la gateway parle au `NpcManager`, qui pose l'ordre dans le
  runtime du PNJ.
- **PNJ distant** : la gateway relaie l'ordre par le canal de contrôle ; sans
  acquittement, mute et expulsion côté serveur.

---

## 5. Qui peut faire quoi

Les rôles existent déjà : `GET /llm` est ouvert à la **modération**, `PUT /llm`
à l'**admin** (`admin/router.rs`). La gateway reprend ce découpage.

| Action | Modérateur | Admin |
|---|---|---|
| Observer (journaux, événements, monde vu, conversations) | oui | oui |
| **Faire taire** / lever le silence | oui, durée plafonnée | oui |
| **Déplacer** : lieu, position, retour maison, arrêt | oui | oui |
| Expulser un PNJ, le mettre en quarantaine | oui | oui |
| Interdire un client ou un propriétaire, geler une persona | non (demande) | oui |
| Coupe-circuit global (`PUT /llm`) | non | oui |

Aucune intervention sans rôle Keycloak valide ; le jeton du modérateur est
celui de l'API admin actuelle.

---

## 6. Les deux interventions de base

### 6.1 Faire taire (`quiet`)

Le PNJ ne produit plus aucune parole, mais **continue sa vie** (routine,
déplacements, écoute).

- **État** : un drapeau `muted_until` (ou « jusqu'à levée ») dans l'état du
  PNJ, avec auteur et motif.
- **Application au plus bas niveau** : vérifiée **au point unique où le PNJ
  envoie du chat vers Horizon**, pas seulement dans l'outil `say`. Ainsi sont
  couverts : les répliques des autres outils (`go_to_place` + `text`,
  `enter_vehicle` + `say`…), les comptes rendus de `LlmTurn::report` et les
  salutations scriptées (`detect_player_and_greet`).
- Le PNJ **entend et mémorise toujours** (le journal reste complet) ; il ne
  parle pas.
- **Coût de calcul** : un PNJ muet n'a aucune raison d'interroger le modèle
  pour rien. Il saute l'appel de décision de parole tant que le silence dure.
- **PNJ distant** : ordre `quiet` au client (coopératif) **et** mute côté
  serveur de jeu (non contournable, §3). La durée est portée par le serveur ;
  le client ne la contrôle pas.
- **Fin** : expiration, levée par un modérateur, ou redémarrage du PNJ (à
  décider : le silence doit-il survivre à un redémarrage ? voir §14).

### 6.2 Déplacer (`move`)

| Ordre | Effet |
|---|---|
| `go_to_place` | marche jusqu'à un lieu de la carte (même liste que les outils du PNJ) |
| `go_to_position` | marche jusqu'à une position choisie par le modérateur |
| `go_home` | retour à sa position de spawn |
| `stop` | arrête le déplacement en cours |

Règles :

- l'ordre est une action de la couche **`Override`**, au-dessus de `Goal` :
  ni la routine, ni `llm_turn`, ni un cerveau distant ne peuvent la
  préempter tant qu'elle dure (§7) ;
- **une fois arrivé** (ou après `stop`), le PNJ **reprend son comportement
  normal**. Pour qu'il n'y retourne pas aussitôt, un ordre peut demander un
  **maintien** (`hold_s`) : le PNJ reste sur place pendant ce délai ;
- la **destination est validée** côté serveur : lieu connu ou position dans les
  bornes de la planète ; un PNJ en véhicule ou assis est d'abord descendu ou
  refusé, selon le choix de §14 ;
- **dernier ordre gagnant** : pas de session de contrôle exclusive ; chaque
  ordre est tracé avec son auteur, et le dernier remplace le précédent.

---

## 7. Priorité dans l'arbitrage

L'arbitrage actuel est `Goal` > `Routine` > `Ambient` (`actions/Layer`). Les
ordres de modération doivent **toujours l'emporter** : ajouter une couche
**`Override`** au-dessus de `Goal`.

- un ordre de déplacement est une action `Override` à durée bornée (arrivée,
  `stop` ou délai) ;
- `quiet` n'est **pas** une action : c'est un drapeau d'état qui filtre la
  parole, de sorte que le PNJ continue d'être arbitré normalement ;
- l'`Override` est conçu pour être réutilisé plus tard par une prise en main
  complète (§12), sans y renoncer.

---

## 8. Canal de contrôle (PNJ distants)

WebSocket sur TLS, JSON. Pas de données de jeu : la perception du client vient
de sa propre session Horizon.

**Authentification** : le client présente le **même JWT** que pour Horizon
(`sub` = identifiant du PNJ). La gateway le valide (signature, expiration,
issuer) et rattache la connexion au PNJ ; aucun secret supplémentaire.

| Sens | `type` | Contenu | Usage |
|---|---|---|---|
| client → gateway | `hello` | version, protocole, capacités | enregistre le PNJ comme **distant** |
| client → gateway | `state` | action en cours, muet ou non, dernière réplique, latence du modèle | observation |
| client → gateway | `ack` | `order_id`, résultat (`done`, `failed`, `refused`) | confirme un ordre |
| client → gateway | `report` | événement, note, erreur (borné) | audit, `npc_events` |
| gateway → client | `order` | `order_id`, `kind`, paramètres, `moderator`, `reason`, `expires_at` | exécution coopérative |
| gateway → client | `query` | `query_id`, `kind` (`memory.list`, `memory.get`), filtre, page, `moderator` | lecture de la mémoire **locale** du PNJ |
| client → gateway | `query_result` | `query_id`, données bornées, page suivante | réponse à une requête |

Un `order` non acquitté dans un délai court déclenche l'alerte « client non
coopératif » ; pour `quiet`, le mute serveur s'applique déjà ; selon la
gravité, expulsion.

### Catalogue des ordres

| Famille | `kind` | Paramètres |
|---|---|---|
| Silence | `quiet`, `unquiet` | `duration_s` (optionnel) |
| Déplacement | `go_to_place`, `go_to_position`, `go_home`, `stop` | lieu / position, `hold_s` |
| Mémoire | `forget` (ordre) ; `memory.list`, `memory.get` (requêtes `query`) | `memory_id` ou tout ; pour un PNJ local, `DELETE /npcs/{id}/memories` existe déjà |
| Sanction | `kick`, `quarantine`, `ban_worker` | motif |

Les paramètres de déplacement reprennent ceux des `Intent` de `llm/tools.rs`
(`GoToPlace`, `Stop`) : **un seul vocabulaire** est maintenu.

---

## 9. Observation

| Donnée | Source existante |
|---|---|
| Journaux de l'instance | `GET /npcs/{id}/logs` (`LogHub`) |
| Événements (`llm_turn`, `llm_step`, `llm_fallback`…) | `GET /npcs/{id}/events` |
| Monde perçu (lieux, véhicules, joueurs à portée) | `GET /debug/world` |
| Notes de mémoire (PNJ local) | `GET /npcs/{id}/memories` |
| Notes de mémoire (PNJ distant) | **nouveau** : `query` relayée au client (mémoire locale) ; **non vérifiable** côté serveur |
| Compteurs et coupe-circuit | `GET /llm` |
| État d'un PNJ distant (`state`) | **nouveau** (canal de contrôle) |
| Flux de conversation en direct | **nouveau** (abonnement côté portail) |

L'observation ne modifie rien ; elle est tracée seulement lorsqu'elle expose
des extraits de conversation (RGPD).

---

## 10. Audit et sanctions

Événements `npc_events` : `mod_quiet`, `mod_unquiet`, `mod_move`, `mod_stop`,
`mod_memory_read`, `mod_forget`, `mod_kick`, `mod_quarantine`,
`mod_ban_worker`, avec :

- **qui** (identifiant Keycloak du modérateur), **quoi**, **quel PNJ**,
  **pourquoi** (motif obligatoire pour toute sanction ; recommandé pour un
  silence ou un déplacement) ;
- la durée, le résultat (`done`, `failed`, `refused`, client non coopératif).

| Sanction | Effet | Réversible |
|---|---|---|
| **Expulsion** | session Horizon coupée ; un PNJ local reprend en scripté | oui |
| **Quarantaine** | compte du PNJ désactivé (`npcs.enabled=false`), persona gelée | oui, admin |
| **Interdiction de worker** | le client ne peut plus ouvrir de canal | oui, admin |
| **Interdiction de propriétaire** | tous ses PNJ en quarantaine | oui, admin |

Rétention : `NPC_EVENTS_RETENTION_DAYS` pour les extraits de conversation ;
plus longue pour les sanctions (à décider).

**Lire l'audit et la santé** (admin panel) :

- `GET /api/admin/moderation/audit` : toutes les interventions, de la plus récente à la plus
  ancienne (`kind`, `npc`, `limit`, `before` = le `next` de la page précédente). L'audit d'un seul
  PNJ reste dans `GET /npcs/{id}/moderation`.
- **Refus de la gateway** : `GET /remote-npcs` donne, pour chaque PNJ distant, `client.refused`,
  le nombre de refus **par motif** depuis sa connexion (`too many acts`, `busy`, `silenced`…).
  Un `too many acts` qui monte, c'est un modèle qui boucle.
- **Santé d'un client** : `GET /gateway-tokens` ajoute à chaque jeton `declared` (ses PNJ, à
  comparer à `maxNpcs`), `connected`, `lastSeen` (dernier mot d'un de ses PNJ) et
  `dropsLastHour` (coupures de canal dans l'heure ; en mémoire, remis à zéro au redémarrage).

---

## 11. Menaces propres à la gateway

| Menace | Mesure |
|---|---|
| Abus d'un modérateur (déplacer un PNJ pour gêner, silence injustifié) | rôles distincts, audit nominatif, durée plafonnée pour les modérateurs, revue périodique |
| Usurpation d'un modérateur | JWT Keycloak validé à chaque requête, rôle vérifié côté serveur |
| Client qui ignore `quiet` | mute serveur (non contournable) ; sinon expulsion |
| Client qui ignore un déplacement | alerte, puis expulsion ; la position reste validée par Horizon |
| Destination dangereuse ou hors carte | validation côté serveur (lieu connu, bornes) |
| Client qui refuse ou falsifie une requête de mémoire | la mémoire n'est pas une preuve ; s'appuyer sur le silence, l'expulsion et les conversations observées côté serveur ; refus répété = non conformité |
| Client tiers sans canal de contrôle | règle de conformité (§3) : silence puis expulsion |
| Lecture abusive de la mémoire par un modérateur | rôle requis, pagination et bornes, audit `mod_memory_read`, information du propriétaire |
| Deux modérateurs en conflit | dernier ordre gagnant, tout tracé |
| PNJ fantôme (client mort, session encore ouverte) | heartbeat ; sans heartbeat, expulsion et reprise locale |
| Fuite de conversations vers un modérateur | lecture tracée, rôles, rétention |
| Portail compromis | capacités limitées à la liste d'ordres ci-dessus ; aucun secret de jeu stocké ; limitation du débit |

---

## 12. Prise en main à la place du PNJ : écartée pour l'instant

Parler en son nom ou le conduire en direct est **volontairement hors
périmètre**. Raisons : un joueur pourrait croire qu'il parle à un PNJ alors
qu'il parle à un modérateur (décision de transparence à prendre d'abord) et
cela demande une latence interactive et une suspension du cerveau.

L'architecture n'y fait pas obstacle : la couche `Override` (§7) et le canal de
contrôle (§8) peuvent accueillir plus tard des ordres `say`, `go_to_position`
en direct, etc., sans refonte.

---

## 13. Intégration dans le code

| Élément | Où | Détail |
|---|---|---|
| Couche `Override` | `actions/mod.rs` (`Layer`), `actions/registry.rs` | au-dessus de `Goal` ; ordres de déplacement |
| Action d'ordre de déplacement | `actions/` (nouvelle, ou réutilise `go_to_place` / `go_to_point`) | bornée dans le temps, tient l'emplacement d'action |
| Drapeau de silence | `npc/state.rs` (`NpcState`) | `muted_until`, auteur, motif |
| Filtre de parole | point d'envoi du chat vers Horizon (côté actions) | refuse tout envoi tant que muet ; `llm_turn` saute l'appel de parole |
| Ordres vers un PNJ local | `npc/manager.rs`, `npc/runtime.rs` | file d'ordres par PNJ, comme `TaskSignal` pour les tâches manuelles |
| Module gateway | `src/gateway/` | `portal`, `registry`, `control` (canal client), `audit` |
| Routes | `admin/router.rs` | `POST /npcs/{id}/quiet`, `DELETE /npcs/{id}/quiet`, `POST /npcs/{id}/move`, `POST /npcs/{id}/stop`, `POST /npcs/{id}/kick`, `POST /npcs/{id}/quarantine` |
| Persistance | migration `0003_moderation.sql` | silence en cours (survie au redémarrage si retenu), `moderation_flags` ; audit dans `npc_events` |
| Keycloak | `keycloak/admin.rs` | désactivation d'un compte PNJ (existe dans `KcAdmin`) |
| Config | `config.rs`, `.env.example` | durée maximale d'un silence modérateur, débit |

Pour un PNJ local, **beaucoup existe déjà** : API admin et rôles, tâches
manuelles qui préemptent le planning (`go_to_position` y figure déjà),
journaux, événements, coupe-circuit. Le travail neuf est la couche
`Override`, le silence au point d'envoi du chat et l'audit nominatif.

---

## 14. Phasage

| Phase | Contenu | Livrable testable |
|---|---|---|
| **0 — Inventaire** | mute chat des joueurs, expulsion, sessions multiples (§3) | tableau « existe / manque » |
| **1 — Silence (PNJ locaux)** | drapeau `muted_until`, filtre au point d'envoi, route admin, audit | un modérateur fait taire un PNJ ; plus aucune parole, y compris les comptes rendus |
| **2 — Déplacement (PNJ locaux)** | couche `Override`, ordres `go_to_*`, `stop`, `hold_s`, validation | un ordre bat `llm_turn` ; le PNJ reprend après l'arrivée |
| **3 — Sanctions** | expulsion, quarantaine, interdictions, reprise locale | un PNJ en quarantaine disparaît et revient en scripté à la levée |
| **4 — Canal de contrôle (PNJ distants)** | `hello`, `state`, `order`, `ack`, mute serveur, expulsion si non coopératif | un client externe obéit au silence et au déplacement |
| **5 — Portail** | interface de modération (panneau admin existant ou nouvelle) | un modérateur opère sans appeler l'API à la main |

Les phases 1 à 3 **n'ont pas besoin du client dédié** : elles valent pour les
PNJ du service et sont utiles dès maintenant.

---

## 15. Tests à prévoir

- **Silence** : aucune parole ne sort, quelle que soit l'origine (`say`, `text`
  d'un autre outil, compte rendu, salutation scriptée) ; le PNJ continue de
  marcher et d'écouter ; l'expiration lève le silence ; pas d'appel de
  décision de parole pendant le silence.
- **Déplacement** : un ordre `Override` n'est jamais préempté par `Goal`,
  `Routine` ou `Ambient` ; reprise du comportement après l'arrivée ; `stop`
  arrête net ; `hold_s` retient le PNJ ; destination invalide refusée.
- **Conflits** : deux ordres rapprochés, le dernier gagne ; tout est tracé.
- **Sanctions** : expulsion ⇒ reprise scriptée locale ; quarantaine ⇒ plus de
  session ; levée ⇒ retour.
- **Non coopération** : client qui n'acquitte pas ⇒ mute serveur puis
  expulsion.
- **Droits** : un modérateur ne peut pas interdire un propriétaire ni couper
  globalement ; un joueur sans rôle n'accède à rien.
- **Audit** : chaque intervention produit un événement nominatif.

---

## 16. Questions ouvertes

1. **Contrôles joueurs réels** (§3) : le mute chat d'un joueur existe-t-il, et
   est-il appliquable à un compte de PNJ ? La phase 0 y répond.
2. **Silence et redémarrage** : **tranché (2026-12-06)** — oui. Le silence est
   gardé dans `npc_moderation` (`muted`, `muted_until`) et remis au PNJ à
   l'ouverture de son canal (`set_mute`, `gateway/remote.rs`).
3. **Déplacer un PNJ en véhicule ou assis** : **tranché** — l'ordre est refusé
   (« the NPC is in a vehicle; stop it first », `gateway/exec.rs`) ; `stop` le
   fait freiner d'abord.
4. **Durée maximale** d'un silence ordonné par un modérateur : **tranché** —
   une heure (`MODERATOR_MAX_MUTE_S`, `gateway/mute.rs`), avec une durée
   obligatoire ; un admin peut le lever ou le laisser sans limite.
5. **Portail** : extension du panneau admin existant ou interface dédiée ?
6. **Gateway dans le service `npc` ou service séparé** : séparé isole la
   surface exposée mais ajoute un composant à déployer. Module interne tant
   que les PNJ distants n'existent pas ?
7. **Rétention** des événements de modération (plus longue que les autres ?).
8. **Visibilité du silence** : un joueur doit-il voir qu'un PNJ a été réduit
   au silence par la modération, ou simplement ne plus l'entendre ?
9. **Preuves** : la mémoire d'un PNJ distant étant locale et non vérifiable, le
   chat est-il journalisé côté serveur, et combien de temps ? C'est cela qui
   permet d'instruire un abus sans la coopération du client.
10. **Délai de grâce** de la règle de conformité (§3) : combien de temps un PNJ
    de joueur peut-il rester en jeu sans canal de contrôle (coupure réseau
    ponctuelle) avant silence puis expulsion ?
