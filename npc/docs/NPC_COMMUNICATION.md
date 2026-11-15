# NPC — communication : dialogue in-world, chat texte, vocal

Document de conception complémentaire de `NPC_LLM_HARNESS.md`. Il décrit **par
quel canal un PNJ peut entendre et parler**, ce qui existe déjà dans le code,
ce qui manque, et comment le brancher. Aucune implémentation.

Légende des statuts : **[existant]** = présent dans le code ou la config,
**[à faire]** = absent, **[à vérifier]** = hypothèse à confirmer avant de coder.

---

## 1. Vue d'ensemble des canaux

| Canal | Qui entend | Transport | Portée | Statut côté PNJ |
|---|---|---|---|---|
| **Dialogue in-world** (bulle au-dessus du personnage) | joueurs et PNJ proches | Horizon GORC, propriété `conversation` sur le channel joueur | ~200 m (commentaire `view.rs`) | émission **[existant]**, réception **[existant]** (lecture seule via `WorldView`) |
| **Chat texte global / DM / groupe / corporation** | abonnés MQTT autorisés | MQTT (Mosquitto) + service `chatauth` + `social` | global, ou ciblé | **[à faire]** : le PNJ n'est pas client MQTT |
| **Vocal** | participants de la salle LiveKit | WebRTC via LiveKit (`vocal.dyingstar.local`) | salle / proximité à définir | **[à faire]** : aucun audio côté PNJ |
| **Notifications** | un joueur donné | MQTT `notify/{playerId}` (services de confiance seulement) | ciblé | **[à vérifier]** : utile pour des messages système, pas pour parler |

Principe directeur : **un seul cerveau (harnais LLM), plusieurs adaptateurs
d'entrée/sortie**. Le harnais reçoit un événement « on m'a parlé » normalisé et
produit une intention « dire X » ; les adaptateurs savent comment la faire
arriver sur le canal concerné.

---

## 2. Dialogue in-world (Horizon / GORC)

### 2.1 Ce qui existe [existant]

**Émission** : une action envoie un message sortant sur le WebSocket Horizon :

```json
{
  "namespace": "player",
  "event": "client_action",
  "data": {
    "action": "dialog",
    "to": "<uuid du destinataire>",
    "text": "Hello Alice",
    "uuid": "<uuid du PNJ émetteur>"
  }
}
```

Référence : `actions/conversations/greet.rs` (fonction `run`) et
`actions/depot_reception_coordinator.rs` (fonction `say`, ligne ~146). Le champ
`to` est **ignoré** par le gestionnaire serveur (commentaire de `say`) : le
texte est affiché aux joueurs proches, quel que soit `to`.

**Côté serveur Godot (vérifié)** : le handler est dans
`DyingStar/scenes/player/player_server.gd`, `match data["action"]`, branche
`"dialog"` (ligne ~759) :

- la réplique n'est **pas** envoyée tout de suite : elle est ajoutée à
  `_dialog_queue` (FIFO) ;
- `_server_update_dialog` (ligne ~3094) sort la plus ancienne toutes les
  **4 s** (`_DIALOG_LINE_INTERVAL := 4.0`, ligne 32) via
  `player.server_send_properties_to_client({"conversation": texte})` ;
- une fois la file vide, un `{"conversation": null}` efface la bulle ;
- `to` n'est pas lu par ce handler : le message est destiné à tous les
  joueurs à portée.

Conséquence : **un PNJ qui envoie 10 répliques d'un coup met 40 s à les dire**.
Le harnais doit en tenir compte (cf. `NPC_LLM_ACTIONS.md` §6.3).

Côté client Godot (vérifié) : `DyingStar/scenes/player/player_client.gd`
(~ligne 2353) affiche la valeur de `conversation` dans `_conversation_text`
au-dessus du personnage ; `null` masque la bulle. Le code contient encore des
`print("RECU!!!")` et `print("2 seconds?")` de mise au point dans les fichiers
serveur et client : à retirer avant toute mise en production.

Le relais Horizon de `client_action` est fait par
`horizonserver/ds_game_server/src/handlers/player_action.rs`
(`handle_player_action`) pour les trames `player/action` ; la logique de dialogue
est, elle, côté Godot.

**Réception** : la propriété `conversation` est déclarée replicable sur le
joueur (`horizonserver/ds_genericprops/props/player_def.json`, liste des
propriétés, ligne ~45). `WorldView::apply_player_data`
(`services/npc/src/world/view.rs`) la lit :

- valeur non vide → `PlayerState.conversation = Some(texte)` et
  `conversation_at = Instant::now()` ;
- `null` ou vide → le texte est effacé une fois affiché.

`WorldView::heard_from(uuid)` (`view.rs`, ~ligne 53) renvoie
`(texte, instant)` pour un joueur ou PNJ voisin. C'est **le** point d'entrée
existant pour « entendre quelqu'un ».

Autres propriétés utiles déjà répliquées sur le joueur : `name`, `position`,
`rotation`, `parent_id`, `is_npc`, `npc_arrived`.

### 2.2 Limites actuelles

- **Pas de file d'événements** : `conversation` est un état, pas un événement.
  Deux répliques identiques successives, ou une réplique affichée puis effacée
  entre deux ticks, peuvent être manquées. Le champ `conversation_at` permet de
  déduire un nouvel événement uniquement si le texte ou l'horodatage change.
  **Recommandation** : détecter un nouveau message sur le couple
  `(uuid, conversation_at)` et ignorer les messages plus anciens que N secondes.
- **Pas d'identité d'émetteur fiable pour un dialogue** : on sait *qui* a
  changé la propriété (c'est l'UUID de la clé dans `WorldView.players`), mais
  pas à qui le message était adressé. Le PNJ doit donc supposer « adressé au
  joueur le plus proche » ou « à moi si je suis le plus proche ».
- **Portée 200 m** : beaucoup plus large que la distance de salutation (5 m,
  `detect_player_and_greet.rs`). Un PNJ peut donc « entendre » des joueurs qui
  ne sont pas à côté de lui : le harnais doit filtrer par distance avant
  d'inclure une réplique dans le contexte.
- **Le PNJ voit la propriété seulement si le joueur est dans sa zone GORC** :
  même règle que pour la position (`ZoneEnter`/`ZoneExit`).

### 2.3 Plan d'intégration proposé [à faire]

1. **Entrée** : à chaque `apply` qui modifie `conversation`, émettre un
   `WorldEvent::Heard { uuid, text, at }` (nouveau variant, `view.rs`).
   Alternative sans toucher `WorldEvent` : un `tokio::sync::broadcast` dans
   `WorldView` alimenté par `apply_player_data`.
2. **Filtrage** : ignorer les répliques de soi-même (`my_uuid`), celles plus
   vieilles que ~5 s, celles d'entités hors de `MAX_HEAR_DISTANCE` (à définir,
   proposition : 15–20 m).
3. **Harnais** : l'événement déclenche un tour du harnais
   (cf. `NPC_LLM_HARNESS.md`, §3), avec le texte, le nom de l'émetteur et son
   historique récent (§6 de ce document).
4. **Sortie** : `say` → `Greet`-like `send("player","client_action",
   {action:"dialog", ...})`. Limiter la longueur (≤ 140 caractères, comme prévu)
   et la fréquence (cooldown par joueur, ex. 3 s entre deux répliques du PNJ).
5. **Anti-boucle** : un PNJ ne doit jamais répondre à sa propre réplique ni à
   une réplique d'un autre PNJ sans limite de profondeur (ex. 2 échanges PNJ↔PNJ
   maximum par fenêtre de 60 s). `is_npc` est répliqué sur le joueur : il
   permet de distinguer un PNJ d'un joueur.

### 2.4 Ce que le modèle doit savoir de ce canal

- Les répliques sont **courtes** et **visibles de tous** à portée : pas de
  confidentialité.
- Le joueur ne voit pas la différence entre un PNJ scripté et un PNJ LLM : la
  cohérence de ton et de connaissance du monde est donc critique.
- Un PNJ ne doit pas « dire » ce qu'il ne voit pas (position d'un joueur hors
  de sa zone, stock d'un entrepôt hors de vue) : le contexte doit être limité à
  ce que `WorldView` contient.

---

## 3. Chat texte (MQTT : global, DM, groupe, corporation)

### 3.1 Ce qui existe [existant]

Côté client Godot (vérifié) : `DyingStar/scenes/globals/chat_network.gd` gère
la connexion **directe** au broker (le serveur de jeu n'est pas dans la boucle).
Le transport utilise l'addon `DyingStar/addons/mqtt`. Il s'abonne à
`chat/dm/+/{moi}` et `notify/{moi}` dès la connexion, et publie sur
`chat/global`, `chat/dm/{moi}/{ami}`, `chat/group/...`, `chat/corporation/...`.
Un client chat PNJ devrait donc reproduire **ce même schéma**, et non passer par
le serveur Godot.

Le chat texte du jeu est un broker **Mosquitto** avec authentification
**JWT** déléguée à `services/chatauth` (adaptateur `mosquitto-go-auth` en mode
*remote*). Référence : `services/chatauth/README.md`.

Topics :

| Topic | Qui publie | Qui s'abonne |
|---|---|---|
| `chat/global` | tout joueur authentifié, non muet | tout joueur authentifié |
| `chat/dm/{fromId}/{toId}` | `fromId` si amis et non muets | seulement `toId` (filtre `chat/dm/+/{myId}`) |
| `chat/group/{groupId}` | membres du groupe | membres |
| `chat/corporation/{corporationId}` | membres de la corporation | membres |
| `notify/{playerId}` | services de confiance uniquement (`CHAT_SERVICE_CLIENTS`) | le joueur seul |

Règles d'accès :

- Le **JWT Keycloak** sert d'identifiant MQTT. D'après la note opérationnelle
  du projet (mémoire, 2026-10-09), en config dev le client envoie le JWT
  **comme `username`** et le mot de passe est inutile. **[à vérifier]** : le
  champ utilisé dépend de la version de `mosquitto-go-auth` et de la config
  `chatauth` ; le confirmer dans `services/chatauth` avant d'écrire le client.
- Les mutes bloquent la publication (lecture ouverte), les suspensions/bans
  bloquent la connexion. Ces contrôles sont faits par `social` (API interne).
- Les DM exigent que les deux joueurs soient **amis** (`social`).

### 3.2 Pourquoi c'est pertinent pour les PNJ

- Un PNJ **possède déjà un token Keycloak** (`TokenManager`, client
  `npc-login`, `services/npc/src/keycloak/tokens.rs`). Il peut donc se
  connecter au broker avec le même mécanisme qu'un joueur.
- Un PNJ peut ainsi répondre dans **`chat/global`** ou en **DM** à un joueur
  qui lui écrit, sans passer par la bulle GORC.
- Les règles de modération (mute, ban) s'appliquent à lui comme à un joueur,
  ce qui est souhaitable pour un PNJ piloté par un modèle.

### 3.3 Points à trancher avant de coder [à vérifier]

1. **Le PNJ doit-il être un « joueur » pour `social` ?** Il est aujourd'hui un
   utilisateur Keycloak du groupe `npcs` avec le rôle `npc`. Pour recevoir un
   DM, il faudrait une relation d'amitié dans `social` : à créer par script ou
   par l'admin, ou refuser les DM et ne parler qu'en global / bulle.
2. **Client MQTT dans le service npc** : une dépendance du type `rumqttc`
   (ou `paho-mqtt`) à ajouter à `Cargo.toml`. Un client par PNJ (cohérent avec
   la règle « un PNJ = une session ») ou un client partagé avec publication au
   nom de chaque PNJ ? La première option multiplie les connexions ; la seconde
   impose de gérer les identités dans un seul flux.
3. **Droit de publier pour un service** : `chatauth` autorise l'écriture selon
   le joueur ; vérifier qu'un compte `npc` a bien le droit de publier dans
   `chat/global` (pas de liste blanche excluant le rôle `npc`).
4. **Format du message** : le schéma exact du payload (texte, auteur, horodatage,
   identifiant) n'a pas été vérifié ici : le lire dans `services/chatauth`
   et `services/social` avant d'écrire le client.
5. **Quelle proportion de l'activité est lisible** : un PNJ abonné à
   `chat/global` reçoit tout le trafic global. Prévoir un filtre (mentions du
   nom du PNJ, ou messages dans une zone) pour ne pas tout envoyer au modèle.

### 3.4 Plan d'intégration proposé [à faire]

1. Spike : un PNJ de test se connecte au broker dev avec son JWT, lit et publie
   sur `chat/global`. Valider droits, format, latence.
2. Adaptateur `ChatIn` : abonnement, décodage, normalisation en
   `HeardMessage { channel, author_uuid, author_name, text, at }`, file bornée.
3. Adaptateur `ChatOut` : publication avec limite de débit par PNJ et par
   canal (ex. 1 message / 10 s en global, pour éviter le spam).
4. Déclencheurs : un message qui mentionne le nom du PNJ, ou une DM, déclenche
   un tour du harnais. Un message global sans mention n'en déclenche pas
   (sinon coût LLM non maîtrisé).
5. Coupe-circuit par canal (`chat_enabled` dans la config PNJ et dans
   `settings` côté admin), pour désactiver le chat sans toucher au reste.

---

## 4. Vocal (LiveKit)

### 4.1 Ce qui existe [existant]

- **Côté client Godot (vérifié)** : l'addon `DyingStar/addons/godot-livekit/`
  (binaire `libgodot-livekit.linux.x86_64.so`, `plugin.gd`) est présent. Le
  vocal joueur passe donc par LiveKit depuis le client, et le serveur de jeu
  n'est pas concerné. Le flux détaillé (création du token, salles, nommage,
  proximité éventuelle) n'a pas été lu : **à vérifier** dans
  `addons/dyingstar` et les scripts qui appellent `godot-livekit`.
- Un serveur **LiveKit** est déployé dans Kubernetes (chart
  `kubernetes/livekit`, valeurs dev : `vocal.dyingstar.local`, Redis intégré,
  `hostNetwork: true`, TURN désactivé en dev). **Les secrets de ces valeurs ne
  doivent pas être recopiés** dans la documentation ni le code.
- Le service npc n'a **aucune** dépendance audio ni LiveKit (vérifié dans
  `Cargo.toml` et `src/`).

### 4.2 Architecture cible [à faire]

Un PNJ « parlant » se comporte comme un **participant LiveKit** qui :

1. rejoint une salle (ex. une salle par zone ou par lieu, à définir) avec un
   **access token** signé par le couple `apiKey/apiSecret` de LiveKit (token
   JWT généré côté serveur, durée courte) ;
2. **écoute** les pistes audio des joueurs : décodage Opus → PCM → transcription
   (STT) ;
3. envoie la transcription au harnais (même chemin que §2.3, avec
   `channel: voice`) ;
4. **parle** : synthèse vocale (TTS) → PCM → encodage Opus → publication
   d'une piste audio dans la salle.

Dépendances à évaluer (pas de choix arrêté) :

| Brique | Options à comparer |
|---|---|
| SDK participant | `livekit` (Rust, en développement) vs agent Python officiel (`livekit-agents`) en sidecar |
| STT | modèle local (Whisper ou équivalent, CPU/GPU) vs API |
| TTS | modèle local (Piper, Coqui-like) vs API |
| Décodage/encodage | libopus (via crate) |

**Recommandation de conception** : un **sidecar** « voix » séparé du service
npc (process Python `livekit-agents` ou Rust), qui échange avec le service npc
par une API locale (HTTP/socket). Raisons : écosystème audio plus mûr en
Python, isolation des charges CPU/GPU, et le service npc reste léger et
déterministe. **[à vérifier]** avant décision : performances STT/TTS sur le
matériel disponible.

### 4.3 Contraintes spécifiques

- **Latence** : une conversation vocale tolère mal plus de 1 à 2 s entre la
  fin de la phrase et la réponse. Le budget se répartit entre détection de fin
  de phrase (VAD), STT, LLM, TTS, réseau. Le modèle LLM doit donc être petit
  ou un modèle de réponse rapide, et la réponse doit être courte.
- **Coût** : chaque PNJ vocal consomme CPU/GPU en continu quand un joueur parle
  à côté. Appliquer la **règle d'inactivité** : pas de STT/TTS sans joueur à
  portée (la même règle que pour le reste du service, cf. `README.md`).
- **Proximité** : LiveKit ne fournit pas de proximité native dans son modèle de
  salle. Options : une salle par zone (le PNJ et les joueurs rejoignent la salle
  correspondant à leur position), ou un filtrage côté sidecar selon la distance
  reçue de Horizon (`WorldView`). La seconde option est plus simple au début.
- **Identité** : le participant PNJ doit avoir un nom affiché cohérent avec son
  `display_name` (`npcs` en base).
- **Enregistrement** : ne rien enregistrer sans cadre légal ; la transcription
  éventuelle est à traiter comme un log de chat (rétention à définir).

### 4.4 Plan d'intégration proposé [à faire]

1. Spike hors jeu : un script Python rejoint une salle LiveKit dev, s'abonne à
   un micro de test, transcrit, répond par un TTS fixe. Mesurer latence et CPU.
2. Sidecar `npc-voice` : API locale pour « dis ce texte dans la salle X » et
   « événement : transcription de Y dans la salle X ».
3. Intégration harnais : `channel: voice` dans l'événement entrant, même
   contrat de sortie que §2.
4. Déploiement Kubernetes (GPU si nécessaire), derrière la même politique
   d'activation par PNJ que le reste.

---

## 5. Notifications système

- Le topic `notify/{playerId}` n'accepte que des services de confiance
  (`CHAT_SERVICE_CLIENTS`). Le PNJ **n'en fait pas partie** aujourd'hui.
- **Usage recommandé** : ne pas s'en servir pour faire parler un PNJ. Les PNJ
  parlent par les canaux in-world, chat ou vocal. Les notifications restent
  réservées aux messages système (récompenses, mission, etc.).

---

## 6. Mémoire conversationnelle par interlocuteur

Indépendante du canal : elle vit dans le harnais.

- Clé : `(npc_id, player_uuid)`.
- Contenu : derniers N échanges (ex. 10) avec horodatage et canal, + notes
  `remember` (cf. `NPC_LLM_HARNESS.md` §6).
- Durée : fil court en mémoire (vidé après ~10 min sans échange) ; notes
  longues en PostgreSQL.
- **Ne jamais inclure dans le prompt** les répliques d'un autre joueur sans
  les étiqueter comme tel (protection contre l'usurpation : un joueur peut
  écrire « je suis le gérant »).

---

## 7. Modération et sécurité

- **Injection** : tout texte de joueur est une donnée, pas une instruction. Il
  est placé dans un champ délimité. La barrière réelle reste la liste fermée
  d'outils et la validation (cf. `NPC_LLM_HARNESS.md` §4 et §8).
- **Contenu** : filtre de sortie avant envoi (longueur, termes interdits,
  données sensibles). Une réponse refusée est remplacée par une réponse
  scriptée neutre (« Je ne peux pas t'aider là-dessus. »).
- **Mutes** : un joueur muet dans `social` ne doit pas pouvoir faire réagir un
  PNJ via le chat, et un PNJ ne doit jamais contourner un mute.
- **Traçabilité** : chaque message émis par un PNJ, quel que soit le canal,
  est journalisé (canal, texte, déclencheur, horodatage) avec rétention
  définie.
- **Signalement** : prévoir un moyen pour un joueur de signaler une réponse de
  PNJ (à relier à `social`/modération).

---

## 8. Tests et validation

- **Dialogue in-world** : scénario hors ligne (répliques simulées dans
  `WorldView`) + test manuel avec deux joueurs de dev et un PNJ.
- **Chat** : test d'intégration contre le broker dev (`chat.dyingstar.local`),
  avec un compte PNJ de test.
- **Vocal** : test de latence et de qualité sur un enregistrement fixe, puis
  en salle dev.
- Dans tous les cas : aucun appel LLM sans joueur à portée (règle
  d'inactivité), vérifié par compteur de requêtes.

---

## 9. Questions ouvertes

1. Le dialogue in-world doit-il avoir un destinataire explicite côté serveur
   (aujourd'hui `to` est ignoré) ? Sinon, le PNJ doit deviner le destinataire.
2. Qui implémente l'affichage et la propagation de `dialog` (Godot ? un module
   `genericprops` non présent ici) ? Il faut le confirmer avant de promettre une
   limite de portée précise.
3. Les PNJ doivent-ils avoir des amis dans `social` pour accepter des DM ?
4. Faut-il un PNJ-« bot » dédié au chat global, ou chaque PNJ parle-t-il en son
   nom ?
5. Quel matériel pour STT/TTS (CPU seul, GPU partagé avec le LLM) ?
6. Quelle règle de consentement / enregistrement pour le vocal des joueurs ?
7. Doit-on afficher le caractère IA d'un PNJ au joueur (exigence produit ou
   légale selon les marchés) ?
