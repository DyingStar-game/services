# Chart `service-npc` : gateway

Le chart vit dans le dépôt `kubernetes`. `service-npc-gateway.patch` y ajoute la
gateway (activée en dev seulement) ; les trois templates nouveaux sont aussi ici en
entier, au cas où le patch ne s'appliquerait plus.

    git apply <services>/npc/deploy/kubernetes/service-npc-gateway.patch

Publier d'abord une image contenant la gateway. Ne jamais exposer le port HTTP entier
(il porte l'API admin) : seulement le chemin exact `/gateway/control`.

## Client du cluster

`service-npc-cluster-client.patch` (à appliquer **après** le premier) ajoute le client
PNJ que le projet fait tourner dans le cluster : un `npc-client` comme les autres, qui
déclare lui-même les PNJ de ses rôles (`clusterClient.population`, 40 par défaut) et
leur donne leurs rôles (`config/roles.yaml`, `config/schedules.yaml`). Les PNJ qu'il a
déclarés, leurs rôles et leur mémoire sont dans son propre SQLite (PVC). La clé de son
jeton est dans un Secret partagé : le service pose le jeton à son démarrage
(`GATEWAY_CLUSTER_KEY`). Templates entiers : `cluster-client-deployment.yaml`,
`cluster-client-pvc.yaml`, `cluster-key-secret.yaml`. Image : cible `client` du
Dockerfile, à publier sous `dyingstar/npc-client`. Le service ne joue aucun PNJ :
déployer les deux ensemble.

    git apply <services>/npc/deploy/kubernetes/service-npc-cluster-client.patch

## API du client du cluster (adminpanel)

`cluster-client-api.patch` (à appliquer **après** les deux premiers) ouvre l'API du client
du cluster au BFF de l'adminpanel : horaires, entrepôts des villages, tâches manuelles,
journal par PNJ (`client-openapi.yaml`, tag Operator). Un Service ClusterIP
`service-npc-cluster-client` (port 9500), jamais exposé hors du cluster ; le jeton est dans
le Secret `service-npc-cluster-client-api` (clé `token`, `clusterClient.api.token` en dev),
que le chart `dyingstar-admin` lit aussi (`NPC_CLIENT_URL`, `NPC_CLIENT_TOKEN`). Template
entier : `cluster-client-api.yaml`.

    git apply <services>/npc/deploy/kubernetes/cluster-client-api.patch

## Keycloak : audiences des PNJ

`keycloak-npc-audiences.patch` (dépôt `kubernetes`, dev et préprod) donne au client
`npc-login` les audiences des API de joueur (`social-api`, `economie-api`,
`inventory-api`, `market-api`, `mission-api`) : dans l'import du realm (realm neuf) et
dans `CLIENT_AUD` du job de bootstrap (realm existant, rejoué à chaque sync). Sans elles,
les services répondent 401 « Invalid token » aux appels qu'un PNJ fait par la gateway.

    git apply <services>/npc/deploy/kubernetes/keycloak-npc-audiences.patch
