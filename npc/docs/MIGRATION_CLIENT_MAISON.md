# Migration des PNJ hébergés vers le client maison (suivi)

But : les PNJ hébergés sont joués par un `npc-client` du cluster (le « client maison »)
au lieu du runtime du service, avec les mêmes comportements.

## Principe (décision du 2026-11-28)

- **La gateway relaie et contrôle**, rien d'autre : perception, actes typés et
  vérifiés, compétences véhicules, modération, débits, heure planétaire. Elle ne
  porte aucune donnée pour les clients (ni mémoire, ni config, ni journal).
- **Le client est autonome** : il donne les rôles (gabarits `roles.yaml`, motifs
  `schedules.yaml` embarqués), garde rôles et mémoire dans son SQLite
  (`client.sqlite`), applique l'emploi du temps et l'élection au dépôt.
- **L'admin = contrôle par la gateway** (silence, déplacement, expulsion, lecture de
  la mémoire par requête). Un contrôle propre aux clients du cluster pourra venir.
- Interrupteur : le jeton `house` (un seul, clé `GATEWAY_HOUSE_KEY`). Tant qu'il
  existe, le service ne fait tourner aucun PNJ ; le supprimer les lui rend.

## État

| Fait (vérifié en réel) | |
|---|---|
| Jeton maison, roster (interrupteur global), service à l'arrêt | ✔ |
| Affectation des rôles par le client (5 magasiniers/village, villageois), gardée au redémarrage | ✔ |
| Emploi du temps, départ hors service, pas de connexion hors service | ✔ |
| Élection du rôle au dépôt dans le client | ✔ |
| Mémoire SQLite (import des anciens JSON), lue par la modération | ✔ |
| Vue complète pour le jeton maison, découpée par budget d'octets | ✔ |
| Actes `interact`, `look`, `kiosk_spawn` ; `drive_to_factory` par compétences | code + tests |
| État en direct dans l'admin (action, statut) | ✔ |
| Chart : client maison, PVC, Secret partagé (rendu helm validé) | ✔ |

## Reste

- Travail au dépôt non vérifiable en réel : Godot ne signale pas l'arrivée au dépôt
  (même résultat avec l'ancien runtime : navmesh).
- L'entrepôt est le dépôt vu le plus proche (le service demandait d'abord à
  universesimulator).
- Économie (`pay`, `wallet`, `social_status`) : plus offerte aux PNJ du client maison.
- Tâches manuelles de l'admin, journal `npc_events` et logs : sans équivalent pour un
  PNJ joué par un client (à définir avec le contrôle des clients du cluster).
- Publier l'image `npc-client`, appliquer les patches du chart.
