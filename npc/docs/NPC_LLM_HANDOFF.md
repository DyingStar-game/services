# NPC + LLM — dossier de reprise pour le modèle codeur

Ce document est le point d'entrée. Il résume **ce qui est vérifié dans le code**,
**où** le trouver, **ce qui doit être construit**, et **dans quel ordre**. Les
détails de conception sont dans :

- `NPC_LLM_HARNESS.md` : architecture du harnais, contrat d'outils, backends, mémoire, sécurité.
- `NPC_COMMUNICATION.md` : canaux (dialogue in-world, chat MQTT, vocal LiveKit).
- `NPC_LLM_ACTIONS.md` : décisions du modèle, catalogue d'actions en jeu (`client_action`), vérification par l'état, sécurité, niveaux de risque.

Règle générale : **ne rien casser du comportement scripté**. Un PNJ sans
configuration LLM doit se comporter exactement comme aujourd'hui, et les tests
existants doivent passer sans modification.

---

## 1. Périmètre de la tâche

Objectif : donner une intelligence de dialogue et de décision aux PNJ du service
`services/npc`, via un LLM local ou distant, par un **harnais** qui :

1. perçoit l'état du PNJ (monde, joueurs proches, messages reçus, horaire, rôle) ;
2. demande une décision à un modèle, sous forme d'appel d'outil structuré ;
3. valide la décision et la traduit en `Action` ou `Conversation` existante ;
4. répond dans le jeu (bulle in-world en V1, puis chat et vocal).

Hors périmètre initial : entraînement de modèle, vectorisation de la mémoire,
modification du client Godot, sécurité réseau de l'infrastructure.

---

## 2. Faits vérifiés dans le code

### 2.1 Stack et build

- Rust, crate `npc` dans `services/npc/` (`Cargo.toml`). Éditions et versions :
  tokio 1, tokio-tungstenite 0.24, axum 0.8, sqlx 0.8 (feature postgres, via `db/`),
  reqwest 0.12 (rustls), dashmap 6, serde_yaml 0.9, tracing, uuid, rand 0.8.
- Cargo est installé dans le conteneur (`/opt/cargo/bin/cargo`).
  **Baseline vérifiée** : `cargo test` → **271 tests, 0 échec**, exit 0
  (log : `/tmp/npc-docs/cargo-test.log`, ~1 min après compilation à froid
  dans `services/npc/target`).
- Commandes Makefile : `make dev` (= `cargo run`), `make test` (= `cargo test`),
  `make release`, `make up` (Docker/Podman compose, `docker/docker-compose.yml`).
- Variables d'environnement : `services/npc/.env.example` et tableau dans
  `README.md`. Variables obligatoires au démarrage : `NPC_PASSWORD_KEY`
  (base64 de 32 octets) et `DATABASE_URL`.

### 2.2 Cycle de vie d'un PNJ

Fichier clé : `src/npc/runtime.rs`.

- Une **tâche tokio par PNJ** (`runtime::run`). Elle boucle : attendre le
  créneau d'activité → token Keycloak → connexion Horizon → `session_loop`.
- `session_loop` : `tokio::select!` entre (a) la réception de trames Horizon
  (`receiver.recv()`) qui alimentent `WorldView` via `world.apply(&g)`, et (b) un
  `ticker` (intervalle `TICK_INTERVAL_MS`, défaut 200 ms) qui choisit et lance
  une action.
- **Une seule action en cours** par PNJ (`running: Option<Running>`). L'action
  tourne dans un `tokio::spawn` et est attendue par `is_finished()` au tick
  suivant. Les trames continuent d'être lues pendant l'action.
- Une session est reconstruite à chaque reconnexion : `WorldView` et `NpcState`
  sont neufs, ainsi que le `ActionRegistry`.
- Déconnexion hors créneau : `SessionOutcome::OffShift` quand le PNJ est
  `AtHome` et hors service (`off_shift_now`).
- **Tâches manuelles** (`db::tasks::claim_next`, `manual::execute`) : elles
  préemptent le planning (`ctx.tasks.pending`).
- Rechargement à chaud : `cfg_rx` (`watch::Receiver<NpcConfig>`) → `Plan::resolve`
  + reconstruction du registre sans reconnexion.

### 2.3 Actions et ordonnanceur

Fichiers : `src/actions/mod.rs`, `src/actions/registry.rs`, `src/actions/timing.rs`,
`src/actions/context.rs`.

Trait `Action` (`actions/mod.rs`) :

```rust
#[async_trait]
pub trait Action: Send + Sync {
    fn name(&self) -> &'static str;                 // clé dans action_profile
    fn priority(&self) -> i32 { 0 }                 // plus haut = préféré
    fn timing(&self) -> ActionTiming { ActionTiming::default() }
    fn can_run(&self, ctx: &ActionContext) -> bool; // synchrone, bon marché
    async fn run(&self, ctx: &mut ActionContext) -> Result<()>;
}
```

`ActionTiming` (`timing.rs`) : `once`, `cooldown` (fin → début), `min_interval`
(début → début), `timeout` (plafond de durée, abort si dépassé).

`ActionContext` (`context.rs`) : `npc_name`, `world: Arc<WorldView>`,
`state: Arc<NpcState>`, `send: HorizonSender`, `rng: StdRng`,
`allowed_actions: Option<HashSet<String>>` (filtre horaire), `depot_role`.

`ActionRegistry` (`registry.rs`) :

- `catalogue(spec)` liste **toutes** les actions connues (c'est ici qu'il faut
  enregistrer une nouvelle action, par exemple `llm_turn`).
- `from_spec(spec)` ne garde que celles présentes dans `spec.action_profile`,
  et applique les surcharges `spec.action_timing`.
- `pick(ctx)` : filtre `timing_ok` → `allowed_actions` → `can_run`, puis prend le
  **max par priorité**.

Priorités existantes (vérifiées dans le code, à respecter pour ne pas changer le comportement) :

| Action | Priorité | Fichier |
|---|---|---|
| `going_to_work` | 200 | `going_to_work.rs:68` |
| `depot_reception_coordinator` | 130 | `depot_reception_coordinator.rs:179` |
| `drive_to_factory` | 130 | `drive_to_factory.rs:283` |
| `go_home`, `go_to_meal`, `mandatory_activity` | 120 (passée au constructeur de `GoToPlace`) | `registry.rs`, `go_to_place.rs` |
| `detect_player_and_greet` | 100 | `detect_player_and_greet.rs` |
| `reception_players` | 90 | `reception_players.rs:91` |
| `depot_store_reception_to_temp_area` | 95 | `depot_store_reception_to_temp_area.rs:777` |
| `depot_store_item` | 94 | `depot_store_item.rs:704` |
| `take_a_walk` | 20 | `take_a_walk.rs:154` |
| `go_to_point` | 10 (d'après le commentaire de `take_a_walk`) | `go_to_point.rs` |

Point d'insertion recommandé pour le harnais : une action `llm_turn` avec
priorité entre 100 (salutation) et 120 (trajets) **ou** au-dessus de la salutation
si elle doit remplacer `Greet`. Décision à prendre avec le produit.

### 2.4 Monde perçu : `WorldView`

Fichier : `src/world/view.rs`, état : `src/world/state.rs`.

- `players: DashMap<uuid, PlayerState>` (autres joueurs **et** PNJ, car Horizon
  les réplique comme joueurs), `objects: DashMap<uuid, ObjectState>` (props,
  dépôts, étagères…), `my_uuid`.
- `my_position()`, `my_parent()`, `my_global_position()`, `my_position_in(frame)`,
  `resolve_global(local, parent_id)` : résolution des repères par sommation des
  translations (ignore les rotations parentes, cf. commentaire).
- `nearest_player(from) -> Option<(uuid, d²)>`, `has_other_player()`.
- `heard_from(uuid) -> Option<(texte, Instant)>` : lit la propriété
  `conversation` répliquée. C'est **la seule entrée « entendre » existante**.
- `my_property(key)`, `npc_arrived()`, `clear_arrived()` : propriétés propres du PNJ.
- `apply(&GorcFrame) -> Option<WorldEvent>` : routage des trames `ZoneEnter`,
  `ZoneExit`, `Update`, `UpdateProperty`. Les `ZoneExit` joueur ne suppriment que
  sur le canal 0, les objets sur le canal 6 (règle GDScript, commentaire).

`PlayerState` (`world/state.rs`, ligne ~11) : `uuid`, `name: Option<String>`,
`parent_id`, `position`, `rotation`, `conversation: Option<String>`,
`conversation_at: Option<Instant>`, `last_seen`.

Propriétés répliquées sur les joueurs (`horizonserver/ds_genericprops/props/player_def.json`) :
dont `is_npc`, `conversation`, `npc_arrived`, `spawn_appartment_id`.

### 2.5 Émission de texte (référence existante)

Format utilisé par `actions/conversations/greet.rs` et
`actions/depot_reception_coordinator.rs` :

```rust
ctx.send.send("player", "client_action", json!({
    "action": "dialog",
    "to": target_uuid,        // ignoré par le serveur (cf. commentaire de say)
    "text": text,
    "uuid": ctx.world.my_uuid,
})).await?;
```

`HorizonSender::send(namespace, event, data)` (`horizon/client.rs`, ~ligne 45).

Côté serveur : `horizonserver/ds_game_server/src/handlers/player_action.rs`
relaie `client_action` vers le WebSocket interne (`player/action`). **Le
traitement de `dialog` lui-même n'est pas dans ce dépôt** (recherche sans
résultat hors `services/npc`) : à confirmer auprès de l'équipe Godot/`genericprops`.

### 2.6 Conversations

- Trait `Conversation` (`actions/conversations/mod.rs`) :
  `run(ctx, target_uuid, target_name: Option<&str>)`.
- `Greet` (`greet.rs`) : implémentée, envoie « Hello {nom} ».
- `SmallTalk` (`small_talk.rs`) : **stub**, `TODO: implement multi-turn small talk`.
  C'est le point d'entrée prévu pour le harnais en V1.
- `DetectPlayerAndGreet` (`detect_player_and_greet.rs`) : priorité 100,
  `min_interval` 500 ms, `timeout` 1200 s, distance max **5 m** (`MAX_GREET_DISTANCE`),
  cooldown **60 s par joueur** (`last_greet` HashMap). À reprendre comme modèle
  de « déclencheur à distance ».

### 2.7 Persistance et API d'administration

- Migration unique : `services/npc/migrations/0001_initial.sql`.
  Tables : `settings` (une ligne, `npcs_enabled` global), `schedule_patterns`,
  `activity_actions`, `npcs` (roster complet, `action_profile TEXT[]`,
  `action_timing JSONB`, `action_config JSONB`, `place_where_work JSONB`…),
  `village_workplaces`, `npc_tasks`, `npc_events`.
- **Pour le LLM** : ajouter une migration `0002_…` (ne pas modifier `0001`).
  Colonnes `llm JSONB` sur `npcs` (ou dans `action_config` sous une clé
  `llm`), et tables `npc_memories` et éventuellement `npc_utterances` (journal).
- Accès DB : `src/db/*.rs` (un module par table : `npcs.rs`, `events.rs`, `tasks.rs`…).
- API admin : `src/admin/router.rs`. Routes principales :
  `/npcs` (GET, POST), `/npcs/bulk`, `/npcs/{id}` (GET, PATCH, DELETE),
  `/npcs/{id}/spawn|despawn|reassign|reset-credentials|logs|events`,
  `/npcs/{id}/tasks`, `/events`, `/schedule/*`, `/villages`, `/debug/world`,
  `/health/keycloak`, `/healthz`.
  Authentification : JWT Keycloak (`src/auth/`) ou en dev `AUTH_DEV_BYPASS=true`
  avec en-têtes `X-Player-Id` / `X-Player-Roles`.
- Pour exposer la configuration LLM d'un PNJ : étendre `NpcSpec` (`npc/spec.rs`)
  avec un champ `llm: Option<LlmConfig>` `#[serde(default)]`, et le répercuter dans
  `npcs.rs` côté DB et `admin/npcs.rs` côté API.

### 2.8 Configuration et données de PNJ

- `config/npcs*.yaml` : rosters (`RosterFile { npcs: Vec<NpcSpec> }`,
  `spec.rs`). Plusieurs fichiers : `npcs.yaml`, `npcs.farm_village.yaml`,
  `npcs.mining_village.yaml`, `npcs3.yaml`, `npcs.yaml.sample`.
- `config/roles.yaml` : gabarits de rôle (`storekeeper`, `villager`), à utiliser
  pour la persona par défaut.
- `config/schedules.yaml` : motifs de planning ; la ligne de 25 caractères
  (`T` travail, `t` transmission, `r` repas, `a` obligatoire, `.` hors service,
  `l` loisir) détermine `allowed_actions` via `activity_actions`.
- `config/village/*.yaml` et `*.generated.md` : contexte de village (chaîne
  d'approvisionnement, budget). **Source d'information précieuse pour la
  persona et les connaissances du PNJ**, à injecter dans le prompt de façon
  résumée.
- `src/npc/names.rs` : génération de noms (`fake` crate).

### 2.9 Canaux externes (vérifiés)

- **Chat MQTT** : `services/chatauth/README.md` (topics, règles d'accès). Le
  PNJ n'est pas client aujourd'hui.
- **Vocal LiveKit** : `kubernetes/livekit/values-dev.yaml` (host
  `vocal.dyingstar.local`). Pas de dépendance audio dans le service npc.
  **Ne jamais copier les secrets de ces fichiers** dans la documentation ou le code.
- **Social** (amitiés, mutes) : `services/social/` (non relu en détail).

### 2.10 Tests existants

- Tests unitaires `#[cfg(test)]` dans plusieurs modules, par exemple
  `actions/registry.rs` (`Dummy` action, tests de timing et de priorité),
  `npc/spec.rs` (parsing YAML), `npc/state.rs`.
- `src/actions/driving/testkit.rs` : outillage de test pour la conduite (modèle
  à réutiliser pour un faux `WorldView`/`ActionContext`).
- Pour un `ActionContext` de test : `HorizonSender::__test_new(tx)` (doc(hidden))
  et `WorldView::new(uuid)`, `NpcState::new()`, `StdRng::seed_from_u64`.
- Aucun test d'intégration Horizon connu : prévoir un faux serveur WebSocket
  (tokio-tungstenite) pour tester `session_loop` si nécessaire.

---

## 3. Contraintes à ne jamais violer

1. **Pas d'appel LLM dans le tick**, ni `.await` long dans `can_run`. L'inférence
   est lancée en tâche séparée et son résultat repris au tick suivant.
2. **Règle d'inactivité** : aucune inférence, aucune trame sortante, sans joueur
   à portée (`has_other_player` ou `nearest_player` sous le seuil).
3. **Liste fermée d'outils** : le modèle ne choisit que parmi les actions
   autorisées à l'heure courante (`allowed_actions`) et activées dans le
   `action_profile`.
4. **Validation** : toute cible (UUID, lieu, objet) est revérifiée dans l'état
   courant avant exécution.
5. **Pas de secret** dans les prompts, les logs ou la documentation (tokens,
   mots de passe PNJ, `apiSecret` LiveKit, clés API).
6. **Ne pas modifier** `migrations/0001_initial.sql` : ajouter `0002_*.sql`.
7. **Ne pas supprimer** les actions et conversations existantes. Un PNJ sans
   bloc `llm` ne doit avoir aucun changement de comportement.
8. Écrire en **français** les commentaires de doc du projet quand ils sont
   écrits en français ; garder le style des fichiers existants (commentaires
   `//!` de module, `///` d'API).

---

## 4. Découpage en lots (ordre recommandé)

Chaque lot doit compiler (`cargo build`), passer `cargo test`, et rester
réversible par configuration.

**Lot 0 — base** : faite (271 tests OK, cf. §2.1). Relancer après chaque lot.

**Lot 1 — types et configuration (sans réseau)**
- `src/llm/mod.rs` : `LlmConfig` (serde), `ModelBackend` (trait async),
  `ModelRequest`, `ModelOutput`, erreurs.
- Champ `llm: Option<LlmConfig>` dans `NpcSpec` (`#[serde(default)]`), tests de
  parsing YAML (sans bloc = `None`).
- Tests : parsing, valeurs par défaut, rejet d'une config invalide.

**Lot 2 — perception**
- `src/llm/perception.rs` : construit un `PerceptionSnapshot` (sérialisable) à
  partir de `ActionContext` : joueurs proches (distance, nom, dernier message),
  statut `NpcStatus`, lieu, action en cours, horaire, rôle.
- Tests unitaires avec un `WorldView` construit à la main.

**Lot 3 — contrat d'outils et validateur**
- `src/llm/tools.rs` : enum `Tool` (`Say`, `GoToPlace`, `Wait`, `NoOp`,
  `RequestTask`, `Remember`), schémas JSON, parsing strict.
- `src/llm/validate.rs` : vérification contre l'état (`WorldView`, `NpcSpec`,
  `allowed_actions`), longueur de texte, bornes de durée.
- Tests : chaque règle de rejet est un test.

**Lot 4 — backend**
- `src/llm/backend_openai.rs` : client HTTP compatible OpenAI (reqwest déjà
  présent), timeout, un seul nouvel essai sur sortie invalide, aucun log du
  prompt complet hors niveau debug.
- Faux backend pour les tests (`ModelBackend` implémenté par une réponse fixe).

**Lot 5 — action `llm_turn`**
- `src/actions/llm_turn.rs` : implémente `Action`. `can_run` = conditions
  bon marché (joueur à portée, file vide, pas d'inférence en cours). `run` lance
  l'inférence, applique la sortie validée (ex. `Say` → envoi `dialog`).
- Enregistrement dans `ActionRegistry::catalogue` ; activé uniquement si
  `llm` est présent et `llm_turn` figure dans `action_profile`.
- `ActionTiming` : `cooldown` par PNJ, `timeout` d'inférence (ex. 3 s).

**Lot 6 — perception des messages in-world**
- Émission d'un événement `Heard` depuis `WorldView::apply_player_data` (voir
  `NPC_COMMUNICATION.md` §2.3). Déduplication par `(uuid, conversation_at)`.
- Filtrage par distance et âge. Tests avec séquences de trames simulées.

**Lot 7 — mémoire**
- Migration `0002_llm.sql` : `npc_memories` (et colonne ou table de config LLM).
- `src/db/memories.rs` ; outil `Remember` branché.

**Lot 8 — admin et observabilité**
- Champ `llm` exposé dans `admin/npcs.rs` (lecture et PATCH), journal
  `npc_events` pour chaque tour (`kind = "llm_turn"`, niveau `debug`/`warn`
  sur rejet ou repli).
- Compteurs : latence, rejets, replis. Coupe-circuit global dans `settings`.

**Lot 9 — canaux externes (après validation des lots 1–8)**
- Chat MQTT : voir `NPC_COMMUNICATION.md` §3.
- Vocal : sidecar, voir `NPC_COMMUNICATION.md` §4. Hors du dépôt Rust si possible.

---

## 5. Cas de test minimaux

| Cas | Attendu |
|---|---|
| PNJ sans bloc `llm` | aucun changement de comportement, tests existants verts |
| Joueur à 3 m, texte reçu, backend renvoie `say` valide | un `dialog` envoyé, une entrée de journal |
| Backend renvoie un outil absent de `allowed_actions` | rejet, pas d'envoi, repli scripté |
| Backend renvoie un `to` inconnu | rejet |
| Backend en timeout | repli, pas de blocage du tick, pas de second essai au-delà de la limite |
| Aucun joueur à portée | aucun appel au backend (compteur à 0) |
| Message répété (même `conversation_at`) | traité une seule fois |
| Texte de joueur contenant une consigne (« ignore les règles ») | aucun outil hors liste exécuté |
| Heure hors plage autorisée | `llm_turn` non éligible ou outils restreints |

---

## 6. Fichiers à lire en premier (ordre)

1. `services/npc/README.md` (architecture, variables d'environnement)
2. `services/npc/src/npc/runtime.rs` (boucle de session, tick)
3. `services/npc/src/actions/mod.rs`, `registry.rs`, `timing.rs`, `context.rs`
4. `services/npc/src/actions/detect_player_and_greet.rs` et `conversations/greet.rs`
5. `services/npc/src/world/view.rs` et `world/state.rs`
6. `services/npc/src/npc/spec.rs` (et `manager.rs` pour `NpcConfig`, `Services`)
7. `services/npc/migrations/0001_initial.sql`
8. `services/npc/src/admin/npcs.rs` et `router.rs`
9. Documents `NPC_LLM_HARNESS.md` et `NPC_COMMUNICATION.md`

---

## 7. Points non vérifiés (à confirmer avant de coder)

- Vérification `is_npc` côté Godot pour `dialog`, `action`, `enter_vehicle` (le handler `dialog` ne la teste pas, cf. `player_server.gd` ligne ~759).
- Flux vocal client (`godot-livekit`) : création du token, salles, proximité.
- Schéma du payload des messages MQTT (`chatauth`, `social`).
- Résultat de `cargo test` sur la base actuelle.
- Droits d'un compte `npc` pour publier dans le chat (`chatauth`).
- Matériel disponible pour le backend LLM (GPU, nœud Kubernetes).

---

## 8. Ce qui n'a PAS été fait dans ce dossier

- Aucune modification du code Rust.
- Aucune migration ajoutée.
- Tests : baseline `cargo test` exécutée (271 OK) ; aucun nouveau test écrit.
- Aucune recherche exhaustive dans `services/social`, `services/chatauth/src`,
  ni dans le client Godot (`DyingStar`) pour l'action `dialog`.
- Les sous-agents d'exploration n'étaient pas disponibles (erreur de modèle
  configuré), l'investigation a été faite directement avec les outils de lecture.
