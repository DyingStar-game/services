# Service NPC — recommandations

État au 2026-12-05. Faits le jour même : le filtre de parole, le plafond d'écritures, les exemples du studio, clippy dans la CI et la correction de `tsconfig.tsbuildinfo` (marqués « Fait »).

## Synthèse

Le service est complet et bien testé. La priorité est de fermer les deux portes
ouvertes par l'ouverture par défaut des jetons, puis de livrer un premier métier
réel. Ordre recommandé :

1. **Fait.** **Filtrer la parole des PNJ dans la gateway** (liste en base, gérée par l'API `/api/admin/speech-blocklist`) : c'est le seul risque public.
   Un PNJ piloté par le LLM d'un joueur parle au nom du jeu.
2. **Fait.** **Plafonner les écritures dans les services du jeu par jeton** (`SERVICE_WRITES_PER_HOUR`, 600 par défaut) : effort
   faible, et cela protège l'économie et le marché.
3. **Fait.** **Corriger les exemples périmés du studio** (faim, cantine ; un test les garde propres) : une heure de
   travail, et ils contredisent la règle « seulement le vrai jeu ».
4. **Livrer le transporteur de cargaison** : la conduite existe déjà, c'est le
   métier le plus proche.
5. **Fait.** **Remplacer les conditions écrites en code par un constructeur** (`studio/src/ui/Conditions.tsx`) : c'est le
   plus grand gain de compréhension du studio.
6. **Fait.** **Garder les répliques non comprises** pour enrichir les dialogues à partir
   des vraies phrases des joueurs.
7. **Fait.** **Accepter une plage de versions du protocole** (`MIN_PROTOCOL_VERSION`) avant que les joueurs soient
   nombreux à utiliser le client.

## Gateway

La gateway borne déjà le débit et la longueur des actes, mais rien ne borne ce
qu'un PNJ dit ni combien d'écritures il fait dans les services. Depuis que les
jetons sont ouverts par défaut (migration `0012`), ces deux points deviennent
les principaux risques d'abus.

| Recommandation | Constat dans le code | Effort |
| --- | --- | --- |
| Filtrer le contenu de la parole (liste de mots et de motifs réglable par l'admin, sans LLM) | `Say` n'est borné qu'à 300 caractères (`gateway/act.rs`) et à 1 phrase/s en rafale de 3 (`gateway/gate.rs`). Un client joueur branché sur un LLM peut faire dire n'importe quoi à un PNJ qui parle au nom du jeu | Moyen |
| Plafonner les écritures dans les services du jeu par jeton (par heure), avec alerte à l'admin | `gateway/remote.rs` limite seulement les appels simultanés (sémaphore) ; toutes les écritures sont ouvertes par défaut sur économie, marché, inventaire, social et mission | Faible |
| Rendre les débits réglables par jeton depuis l'admin | Fait : `writesPerHour` et `sayPerMinute` sur chaque jeton (`PATCH /gateway-tokens/{id}`, migration `0014`) | Fait |
| Laisser les joueurs signaler un PNJ | Fait : `POST /api/npcs/{id}/report` (motif, note de 300 caractères ; une fois par PNJ et par jour, dix par heure) et `GET /api/admin/reports` pour le personnel (migration `0015`). **Reste à faire hors de ce dépôt** : exposer la route par l'Ingress, ajouter un bouton dans le jeu et un écran dans le panneau admin | Fait côté service |
| Trancher les questions ouvertes de `docs/NPC_GATEWAY.md` §16 | Fait pour les questions 2, 3 et 4 (le code y répondait déjà) | Fait |

Le filtre de parole doit rester dans la gateway : c'est un contrôle, conforme au
principe « portail de sécurité, pas cerveau ». Il refuse l'acte et note le motif
dans l'audit, comme les refus actuels.

## Client et cerveau

Le prochain vrai gain de jeu est un métier complet. Le transport de cargaison
est le plus proche : la conduite du camion du garage à l'usine existe déjà
(`actions/drive_to_factory.rs`, compétence `Drive` dans `gateway/skill.rs`).

1. **Bloqué côté jeu : le jeu ne laisse conduire aucun PNJ, et rien ne charge ni ne décharge une cargaison** (`docs/NPC_METIERS.md`). **Transporteur de cargaison en premier.** Il manque surtout le chargement et
   le déchargement, plus un gabarit dans le studio. On réutilise ce qui existe
   pour le camion, le kiosque et la route.
2. **Taxi ensuite.** Il combine la conduite et `follow_player` /
   `reception_players`. Il faut une action de jeu « monter comme passager » et
   une règle de paiement passant par le service économie.
3. **Mineur quand le jeu aura l'action de minage.** Pas de gabarit avant : la
   règle « seulement ce que le jeu permet » s'applique.
4. **Fait** (`docs/NPC_METIERS.md`). **Un contrat par métier**, écrit avant le code : les compétences gateway
   qu'il utilise, les appels aux services, les lieux et le gabarit studio. C'est
   la check-list qui dira si un métier est « réel ».
5. **Fait** (`LLM_DAILY_TOKENS_PER_NPC`). **Budget LLM par PNJ.** Le coût est déjà mesuré et affiché (tableau de bord),
   mais seul le temps d'un tour est borné. Un plafond d'appels ou de jetons par
   PNJ et par jour éviterait les mauvaises surprises chez les joueurs qui paient
   leur serveur de modèle, avec un repli sur le cerveau sans LLM.
6. **Fait** (`llm/summary.rs`, au-delà de 12 notes sur une personne). **Mémoire longue qui s'entretient.** Les notes sont courtes (200 caractères)
   mais rien ne les résume ni ne les oublie. Un résumé périodique par joueur
   connu garderait le rappel pertinent quand un PNJ vieillit.

## Studio

Le studio est presque entièrement en français (845 textes). Le principal
obstacle restant est que les conditions s'écrivent encore comme du code, par
exemple `need.hunger > 50` ou `at.canteen, has.meal`.

1. **Un constructeur de conditions à la place du texte libre.** Trois listes :
   le sujet (besoin, lieu, objet, dialogue fait), l'opérateur (est, dépasse, est
   sous) et la valeur. Le texte `need.hunger > 50` reste visible en mode avancé.
   Cela supprime les fautes de syntaxe et l'anglais d'un coup.
2. **Corriger les exemples périmés.** Les aides du studio citent encore la faim
   et la cantine (`mind.conditionExample`, `mind.urgentExample`,
   `mind.canteenHasMeal`, `dialogue.needHunger60Done`), alors que ces mécaniques
   ont été retirées le 2026-12-01. Il faut des exemples tirés du vrai jeu
   (dépôt, accueil des joueurs, mission). Un test peut l'imposer, comme celui
   qui vérifie déjà la traduction de chaque identifiant.
3. **Déjà couvert** : les six formes de courbe sont dites en mots et chacune a sa phrase (`86665c9`). **Les courbes par préréglages.** En mode simple, proposer « de plus en plus
   pressant », « seulement quand c'est urgent », « constant », avec la courbe
   dessinée et sa phrase. Le réglage point par point reste dans le mode avancé.
4. **Déjà là.** La vue en direct donne le deuxième objectif et son score
   (`why.rival`, `studio/src/why.ts`) : c'est le « pourquoi pas ».
5. **Fait** (`studio/src/lib/preview.ts`). **Un aperçu avant de publier.** Un passage du banc de test sur les
   situations gardées quand on enregistre un cerveau. Il signale si un objectif
   ne gagne plus jamais.

## Dialogues

Les dialogues tolèrent déjà les fautes de frappe, les accents, la casse et les
pluriels (`dialogue/mod.rs`). Il reste trois trous, tous comblables sans
modèle :

1. **Fait.** **Les mots courts ne tolèrent aucune faute.** C'est voulu, pour ne pas
   confondre « oui » et « non ». Une petite table d'écriture SMS et phonétique
   (« ki » → « qui », « sa » → « ça », « koi » → « quoi », « ok » → « oui »)
   couvrirait la plupart des cas, sans risque de confusion.
2. **Fait en partie** (table commune de mots de même sens ; pas de liste propre à chaque dialogue). **Les synonymes.** Un auteur écrit « travail », le joueur tape « boulot ».
   Un dictionnaire de synonymes partagé, plus une liste propre à chaque dialogue
   modifiable dans le studio, réglerait ces cas.
3. **Fait** (`client/unheard.rs`, `studio/src/character/Unheard.tsx`). **Savoir ce que les joueurs tapent vraiment.** Garder les répliques que le
   PNJ n'a pas comprises (anonymisées, quelques jours) et les montrer dans le
   studio, sur le dialogue concerné, avec un bouton « ajouter comme mot-clé ».
   C'est le moyen le moins cher d'améliorer la compréhension, parce qu'il part
   des vraies phrases.

## Qualité, tests et distribution

La base est saine : 608 tests Rust, une base PostgreSQL par test dans la CI, les
tests du studio et une vérification que les types du studio suivent
`client-openapi.yaml`. Les manques sont ailleurs.

| Recommandation | Constat | Effort |
| --- | --- | --- |
| Ajouter `cargo clippy -- -D warnings` à `build-pr-npc.yaml` | Fait : étape ajoutée à la CI (une boucle de `dialogue/mod.rs` a dû être corrigée) | Fait |
| Un test de bout en bout gateway + client contre un Horizon factice | Pas fait : il n'existe aucun faux Horizon dans le dépôt, et en écrire un demande le protocole d'Horizon (poignée de main, trames GORC) | Moyen |
| Découper les gros fichiers du client | Fait pour `client/store.rs` (1 387 → 939, la partie opérateur dans `store/operator.rs`) et `client/api.rs` (2 065 → 1 574, les comportements dans `api/behaviours.rs`). Reste `client/brain.rs` (1 337) | Fait en partie |
| Retirer du dépôt ce qui n'est pas du code | `studio/tsconfig.tsbuildinfo` (fichier de build) était suivi par git : retiré de l'index et ignoré | Fait |
| Accepter une plage de versions du protocole | Fait : `MIN_PROTOCOL_VERSION`..`PROTOCOL_VERSION` | Fait |
| Annoncer les mises à jour dans le studio | Fait : `NPC_CLIENT_LATEST` sur la gateway, repris par le client dans `/api/status` (`latestClient`) et signalé dans le studio | Fait |

## Sujets mis de côté

| Sujet | Pourquoi il est en pause | Ce qui le rouvrirait |
| --- | --- | --- |
| Voix des PNJ (synthèse et reconnaissance vocale) | Aucun moteur à la fois naturel et assez rapide : Qwen3-TTS 0.6B est assez bon mais 4,6 fois plus lent que le temps réel (`docs/NPC_COMMUNICATION.md` §4) | Un moteur qui n'a ni voix de robot ni voix d'IA et tourne plus vite que le temps réel sur une machine de joueur |
| Point d'apparition et village de domicile choisis par la gateway | Demande de modifier Horizon, qu'on ne veut pas toucher | Une évolution d'Horizon prévue pour une autre raison, ou une API d'apparition déjà exposée par Horizon |

En attendant, le studio ne devrait pas laisser croire que le domicile est libre.
Le choix « là où il apparaît » (`studio/src/definition/Sections.tsx`) peut
rester, avec une phrase disant qu'il sera fixé par le jeu plus tard.
