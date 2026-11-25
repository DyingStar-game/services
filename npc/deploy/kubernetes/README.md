# Chart `service-npc` : gateway

Le chart vit dans le dépôt `kubernetes`. `service-npc-gateway.patch` y ajoute la
gateway (activée en dev seulement) ; les trois templates nouveaux sont aussi ici en
entier, au cas où le patch ne s'appliquerait plus.

    git apply <services>/npc/deploy/kubernetes/service-npc-gateway.patch

Publier d'abord une image contenant la gateway. Ne jamais exposer le port HTTP entier
(il porte l'API admin) : seulement le chemin exact `/gateway/control`.
