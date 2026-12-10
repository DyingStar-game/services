# Migration des PNJ hébergés vers le client du cluster (suivi)

But : les PNJ hébergés sont joués par un `npc-client` que le projet fait tourner dans le
cluster (« le client du cluster ») au lieu du runtime du service, avec les mêmes
comportements. **Fait** : le runtime du service est retiré (2026-11-29). Il n'y a que
**la gateway PNJ** (le service) et **des clients PNJ** ; celui du cluster n'a rien de
particulier hormis un jeton dont la clé est posée au démarrage.

## Principe (décision du 2026-11-28)

- **La gateway relaie et contrôle**, rien d'autre : perception, actes typés et
  vérifiés, compétences véhicules, modération, débits, heure planétaire. Elle ne
  porte aucune donnée pour les clients (ni mémoire, ni config, ni journal).
- **Le client est autonome** : il donne les rôles (gabarits `roles.yaml`, motifs
  `schedules.yaml` embarqués), garde rôles et mémoire dans son SQLite
  (`client.sqlite`), applique l'emploi du temps et l'élection au dépôt.
- **L'admin = contrôle par la gateway** (silence, déplacement, expulsion, lecture de
  la mémoire par requête). Un contrôle propre aux clients du cluster pourra venir.
- Les PNJ sont **déclarés par les clients** (migration `0010`) : le client du cluster
  déclare ceux de ses rôles (`NPC_POPULATION`) ; les 8 PNJ existants sont passés à son
  jeton. Même perception pour tous les clients (plus de vue complète). Le service ne
  joue aucun PNJ : **sans client du cluster déployé, aucun PNJ du projet n'est en jeu**
  (déployer le service et `service-npc-cluster-client.patch` ensemble).
- **Ce que garde le service** : l'identité des PNJ (compte Keycloak, nom, planète, jeton
  qui les tient), les jetons de la gateway et leurs droits, la modération, les
  événements.
  Rôles, horaires, lieux, mémoire et modèle sont au client (migration
  `0009_npc_identity_only.sql` : colonnes de comportement et tables `npc_memories`,
  `npc_tasks`, `schedule_patterns`, `activity_actions`, `village_workplaces` supprimées ;
  la mémoire n'est pas reprise, les PNJ repartent de zéro).

## État

| Fait (vérifié en réel) | |
|---|---|
| Jeton du cluster, déclaration des PNJ par les clients, cession entre clients ; runtime du service retiré | ✔ |
| Affectation des rôles par le client (5 magasiniers/village, villageois), gardée au redémarrage | ✔ |
| Emploi du temps, départ hors service, pas de connexion hors service | ✔ |
| Élection du rôle au dépôt dans le client | ✔ |
| Mémoire SQLite (import des anciens JSON), lue par la modération | ✔ |
| Même perception pour tous, propriétés de jeu à portée, découpée par budget d'octets | ✔ |
| Actes `interact`, `look`, `kiosk_spawn` ; `drive_to_factory` par compétences | code + tests |
| État en direct dans l'admin (action, statut) | ✔ |
| Chart : client du cluster, PVC, Secret partagé (rendu helm validé) | ✔ |

## Reste

- Travail au dépôt non vérifiable en réel : Godot ne signale pas l'arrivée au dépôt
  (même résultat avec l'ancien runtime : navmesh).
- L'entrepôt est le dépôt vu le plus proche (le service demandait d'abord à
  universesimulator).
- `pay`, `wallet`, `social_status` passent par le relais des services de la gateway ;
  à vérifier en jeu une fois les audiences de `npc-login` posées
  (`keycloak-npc-audiences.patch`).
- Repris dans le client (2026-11-29, `src/client/operator.rs`) : l'adminpanel les
  demande **au client du cluster**, pas à la gateway (Service `service-npc-cluster-client`,
  port 9500, dans le cluster seulement, jeton `NPC_CLIENT_API_TOKEN` partagé avec le BFF ;
  `X-Npc-Actor` dit qui change quoi). Mêmes routes et mêmes formes que l'ancien service,
  sans `/admin` :
  - **horaires** (`/api/schedule/…` : motifs, import, actions par activité, légende),
    versionnés dans le SQLite du client (`content`, sorte `schedules`) et joués tout de
    suite ;
  - **villages et entrepôts** (`/api/villages`, `PUT|DELETE /api/villages/{code}/workplace`) :
    un entrepôt posé à la main passe avant le plus proche vu ; ses magasiniers y vont à
    leur prochaine session ;
  - **tâches manuelles** (`/api/task-kinds`, `/api/npcs/{id}/tasks`) : `go_to_position`,
    `run_action`, `wait`, jouées par le cerveau à la place de ce que fait le PNJ, dans
    l'ordre ; `forceOnline` le fait entrer hors service ; une tâche en cours quand le
    client s'arrête finit en `failed` ;
  - **journal par PNJ** (`/api/npcs/{id}/logs`, `NPC_LOG_BUFFER_LINES` lignes en mémoire) ;
  - **configuration d'un PNJ** (`GET|PATCH /api/npcs/{id}/config`, `POST …/reassign`) : son
    rôle, son village et son créneau (son affectation), et par-dessus son rôle ce qu'on
    pose à la main (motif, actions, lieux, réglages des actions ; `null` = retour au rôle),
    gardé dans le SQLite du client et repris tout de suite s'il joue. Un PNJ joué sur une
    définition se règle dans le studio de son propriétaire (409).
  Chart : `deploy/kubernetes/cluster-client-api.patch` (après les deux autres).
- Retirés sans équivalent : la coupure du modèle depuis l'admin (le modèle est au
  client), la vue de debug du monde (`/api/admin/debug/world`).
- Ordres de déplacement de la modération : position, lieu visible ou maison connue ;
  plus de « va au travail » (le lieu de travail est au client).
- Publier les images (service, `npc-client`), appliquer les patches du chart ; les
  variables du service devenues inutiles (`ROLES_PATH`, `SCHEDULES_PATH`,
  `UNIVERSESIMULATOR_URL`, `LLM_*`, `SPAWN_STAGGER_MS`, `TICK_INTERVAL_MS`,
  `NPC_LOG_BUFFER_LINES`) peuvent quitter le chart du service.
