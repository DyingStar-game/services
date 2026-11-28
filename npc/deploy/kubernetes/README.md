# Chart `service-npc` : gateway

Le chart vit dans le dépôt `kubernetes`. `service-npc-gateway.patch` y ajoute la
gateway (activée en dev seulement) ; les trois templates nouveaux sont aussi ici en
entier, au cas où le patch ne s'appliquerait plus.

    git apply <services>/npc/deploy/kubernetes/service-npc-gateway.patch

Publier d'abord une image contenant la gateway. Ne jamais exposer le port HTTP entier
(il porte l'API admin) : seulement le chemin exact `/gateway/control`.

## Client maison

`service-npc-house.patch` (à appliquer **après** le premier) ajoute le client maison :
un `npc-client` dans le cluster qui joue tous les PNJ sans jeton de joueur et leur
donne lui-même leurs rôles (`config/roles.yaml`, `config/schedules.yaml`). Ses rôles
et la mémoire de ses PNJ sont dans son propre SQLite (PVC). La clé du jeton maison
est dans un Secret partagé : le service crée le jeton à son démarrage
(`GATEWAY_HOUSE_KEY`). Templates entiers : `house-client-deployment.yaml`,
`house-client-pvc.yaml`, `house-key-secret.yaml`. Image : cible `client` du Dockerfile,
à publier sous `dyingstar/npc-client`.

    git apply <services>/npc/deploy/kubernetes/service-npc-house.patch
