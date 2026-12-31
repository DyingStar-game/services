# Plan général d'implémentation — moteur de population (citoyens d'abord)

- **Statut :** plan de travail **non engagé** : rien n'est implémenté, aucun ADR.
- **Date :** 2026-12-10. **Version 2**, vérifiée dans le code (la v1 contenait des erreurs, voir §1).
- **À lire avant :** `2026-12-10-faune-train-population.md` (décisions de conception).
- **Périmètre :** les **citoyens des villages** de tarsis_3. Faune plus tard (lore), train hors sujet.
- **Vérifié sur :** `services` develop `6d5488f` et `feat/npc-llm-harness` `52c2351` (**depuis fusionnée** ; relu sur develop `0a62000` le 2026-12-12), `horizonserver`
  develop `55fa929`, `DyingStar` `092f8008`. Lecture seule : rien n'a été exécuté ni mesuré.

## 1. Ce que la vérification a corrigé

| La v1 disait | Le code dit | Conséquence |
|---|---|---|
| `villages.population` devient la somme des cohortes | `upsert_village` **réécrit** cette colonne depuis persistence à chaque resynchronisation (15 min par défaut, `SIM_POLITICAL_REFRESH_MINUTES`) | garder cette colonne comme **valeur de départ** ; population vivante dans une table à part |
| Les flux sont des taux fixes, à passer « par habitant » | le fichier monde a déjà `perThousand`, mais le taux est multiplié par la population **une seule fois**, à la création (`insert_flow_if_missing`) ; pareil pour les seuils (`policies`) | recalculer taux et seuils au tick, ou garder le taux pour mille en base |
| Naissances et famine selon la nourriture disponible | l'économie de tarsis_3 ne connaît **que l'or** (`ore.gold`, `ingot.gold`) : **ni eau ni nourriture** | facteur nourriture **neutre** tant que la ressource n'existe pas (§5) |
| economie / inventory à modifier pour les notables | les deux ont **déjà** le détenteur `npc`, avec un UUID opaque, et economie a une clé d'idempotence | aucune modification ; seulement des méthodes à ajouter au client de universesimulator |
| La part sans héritier va à la trésorerie de la commune | chaque village a bien sa commune dans social, mais seul le portefeuille de la **fédération** est créé | portefeuille communal à créer, ou fonds interne (§6) |
| Biens physiques lootables en phase 2 | universesimulator ne fait que **lire** persistence ; il ne peut pas poser d'objet dans le monde | reporté en phase 4, posé par le serveur de jeu |
| Le service `npc` applique les quotas et lit les faits | **Mis à jour 2026-12-12 :** `feat/npc-llm-harness` est **fusionnée dans `develop`** (PR #75). La gateway relaie et contrôle, **sans données** ; l'ancien code (`src/mind`, `planning`, `horizon`) y coexiste encore, **destiné à être migré vers le nouveau système** (confirmé par l'utilisateur 2026-12-12) : ne rien bâtir dessus | c'est le **client du cluster** qui lit universesimulator et déclare les PNJ ; la gateway garde son plafond `maxNpcs` (1 à 500 par jeton) |
| Horizon : aucun changement, aucun impact | aucun changement de protocole, mais **chaque figurant simulé par le serveur passe par Horizon** | voir phase 4, la partie la plus risquée |
| Événements « tir, crime, attaque » | je n'ai trouvé **ni arme ni combat** dans le jeu | commencer par ce qui existe : dégâts d'infrastructure (ADR 0022), pannes (ADR 0020) |
| Rattrapage plafonné à créer | existe : `MAX_ELAPSED_H = 24` h par tick | à réutiliser ; avec 1 an = 1 jour, rattrapage maximal = 1 an |
| « Chiffrer un village type » reste à faire | **déjà fait** sur la branche NPC : `npc/design/village/mining_village.yaml` | en partir |

Confirmé : tick à un seul écrivain, graphe de routes entre villages, un PNJ = un compte Keycloak + une
session Horizon, donc **notable ≠ PNJ**.

## 2. Décisions de l'utilisateur (2026-12-10)

- **Tout est réglable**, et **les vraies valeurs ne sont pas nécessaires au début** : valeurs provisoires,
  à fixer plus tard avec le lore et les game designers.
- **Un village = une seule unité.** Les **quartiers** n'existent que dans les **grandes villes** et y seront
  définis par des **POI**. Première itération : **villages seulement**.
- **Une seule économie, une caisse réelle par village** (remplace « argent simulé » et tout passage
  simulé → réel) : le patrimoine d'un habitant est une **part** de la caisse de son village (§6 bis).
  Pas de compte economie par habitant ni par notable : seul un notable **incarné** a le sien.
- **Un parent notable suffit, à 100 %**, pour la première expérience ; le réglage reste disponible.
- **Présence mixte des notables** : quelques **personnages fixes par village** (maire, marchand), toujours
  incarnés, et d'autres qui **se relaient** selon les joueurs présents. Les deux nombres sont réglables.
- **Un poste ne s'hérite pas** : à la mort du titulaire, **le village choisit un nouveau** (l'argent, lui,
  s'hérite).
- **Politique réservée aux PNJ au départ.** Elle s'ouvrira aux joueurs un jour, pas au début. L'API sociale
  laisse un joueur créer une entité politique : c'est **volontaire, on n'y touche pas** ; il suffit que le jeu
  ne le propose pas.
- **Nomination ou tirage selon le poste (décidé le 2026-12-12)** : le lore d'ARES est proche d'une dictature, le
  pouvoir **nomme** ses maires, il ne les fait pas élire. Réglage `post_<poste>_filling` : 0 = le village tire au sort
  (pondéré), 1 = le pouvoir souverain **nomme** le notable adulte de meilleur score (sans hasard ; à égalité, le plus
  petit identifiant), 2 = élection (**pas écrite**, tirée comme 0 en attendant). Par défaut : maire = 1, marchand = 0 ;
  réglable par type de village ou par village. Dans `social`, la nomination garde « au nom de » l'entité fédérale
  (`appointedBy`, journal politique).
- **Métiers = postes (décidé le 2026-12-12)** : un métier se **nomme** ou se **tire** comme si les villageois le
  choisissaient, selon `post_<métier>_filling` (0 tirage, 1 nomination). Registre des postes : `mayor`, `merchant`,
  `storekeeper` (le magasinier, seul métier que le jeu a vraiment) ; un nouveau métier réel s'ajoute dans
  `population::posts::KINDS` avec ses deux réglages. `storekeeper` : aucun par défaut (`post_storekeeper` = 0), un village
  ou un type de village l'active. **À la main** : `PUT /api/admin/villages/{id}/posts/{poste}` (`notableId`, ou `null`
  pour vacant) et `GET /api/admin/population/posts`. Plusieurs titulaires : `post_<métier>` est un **nombre** de postes (`post_storekeeper` = 5 donne
  `storekeeper`, `storekeeper_2` … `storekeeper_5`, jusqu'à 50) ; un même notable ne tient jamais deux postes du même
  métier ; la nomination à la main vise un poste par son nom (`storekeeper_3`). Limites : le notable d'un métier n'est pas encore relié au
  gabarit de rôle du client (`roles.yaml`), il joue le gabarit générique ; une nomination à la main pendant un pas de
  simulation peut être écrasée par ce pas (fenêtre de quelques secondes).
- **Révocation (décidé le 2026-12-12)** : ARES peut **révoquer** un maire. Côté simulateur, c'est la route admin des postes
  (nommer un autre notable, ou `null` = vacant). Côté `social`, `appoint-head` accepte `replaceNpc` (un chef PNJ en place
  cède, un chef **joueur** jamais : 409) et `POST /politics/{id}/revoke-head` retire la tête à un PNJ (le chef attendu
  doit être celui en place, pour qu'un appel tardif n'ôte pas son successeur ; jamais un joueur). Le client nomme avec
  `replaceNpc`, reprend la tête à un maire qui n'a plus le poste (autre titulaire, vacant, mort) et le journal
  politique garde `appointedBy` / `revokedBy` (l'entité d'ARES).
- **Élections (décidé le 2026-12-12)** : possibles un jour, **hors ARES et Sandbox**, pour les villages et villes de
  joueurs ; **pas au début du jeu**. Le mode 2 de `post_<poste>_filling` reste réservé et tiré au sort en attendant.
- **Paliers de test de performance (2026-12-12)** : pour repartir à une taille donnée par village,
  `POST /api/admin/population/reset { "perVillage": 5000, "confirm": true }` (admin) vide cohortes, notables, caisses,
  postes et incarnations, remet l'horloge à zéro et donne cette taille à tous les villages ; le moteur refonde ses
  cohortes au tick suivant (la resynchronisation depuis la persistance réécrit `villages.population` toutes les
  15 min : rejouer le palier si elle est passée). Le même palier redonne les mêmes notables (graine). Deux
  mesures, à lancer à la main en `--release` : le moteur pur (sans base) `POP_TIERS=250,1000,5000,20000,65000 cargo test
  --release population::perf -- --ignored --nocapture`, et le tick réel avec la base `DATABASE_URL=… cargo test
  --release tick_cost_by_tier -- --ignored --nocapture`. Mesuré ici (118 villages, moteur pur) : 250 hab. par village
  0,2 ms par pas pour tout le monde, 5 000 : 1,2 ms, 20 000 : 4,6 ms, 65 000 (7,7 millions d'habitants, 50 000
  notables) : 13 ms. Linéaire. Le coût réel était l'écriture en base, un aller-retour par notable : 0,5 ms par notable
  à chaque tick, 3 s pour fonder 1 285 notables ; les écritures sont maintenant groupées (quelques requêtes par
  village), le tick ne dépend plus du nombre de notables (≈ 170 ms sur 3 villages de test, dont l'essentiel n'est
  pas la population). Le côté Godot (la foule affichée) se mesure sur l'hôte, palier par palier avec la même route.
- **Tests sur M0001 (2026-12-12)** : M0001 est un village minier de 250 habitants (rayon 1 000 m), bâti depuis le layout
  `ares_village_mining.tscn` (13 habs, dépôt, garage, téléporteur, distributeur). Palier sur lui seul :
  `POST /api/admin/population/reset { "villageId": "<uuid de M0001>", "perVillage": 5000, "confirm": true }` (les autres
  villages gardent cohortes, notables et horloge) ; le village est refondé au tick suivant, sans attendre l'heure (un
  village non fondé l'est tout de suite). Côté Godot : `VillageCrowd` dessine `crowd_size` capsules (au plus
  `max_drawn`, 300 par défaut) sur les lieux du layout (`CrowdPlaces`), le coût est écrit dans le journal toutes les
  5 s (`[VillageCrowd] M0001: N drawn of M, moved in X us`).
- **Budget d'affichage par le simulateur (2026-12-12)** : `crowd_draw_cap` (réglage par défaut / type / village, 300 par défaut)
  est le nombre maximal de citoyens qu'un client dessine ; il part dans les faits du village (`drawCap`), le serveur Godot le
  réplique avec la foule (propriété `crowd_cap`) : aucun paramètre à passer à un client lancé par le panneau de dev.
  `PUT /api/admin/population/settings { scope: "village", scopeKey: "<uuid>", key: "crowd_draw_cap", value: 900 }`.
- **Choix du titulaire d'un poste** : poste vacant pendant un délai réglable, puis tirage au hasard pondéré par
  un score (caractère, ancienneté, patrimoine ; poids réglables) parmi les notables adultes du village.
- **La nourriture arrive prochainement** dans le jeu : le facteur nourriture est prévu dès le départ,
  neutre jusque-là.

## 3. Données de départ disponibles

| Lieu (POI de tarsis_3) | Nombre | Population actuelle | Simulé aujourd'hui |
|---|---:|---:|---|
| Village minier | 71 | 250 chacun | oui, s'il a un dépôt |
| Village usine | 47 | 1 000 chacun | oui, s'il a un dépôt |
| Ville ferroviaire | 15 | 0 (conception : 2 000) | non |
| Ville aéroport | 7 | 0 (conception : 5 000) | non |

- Total actuel : **64 750 habitants** dans 118 villages. Un village sans dépôt est ignoré par l'import, et
  un village dont les dépôts disparaissent est désactivé : sa démographie doit alors être **gelée**.
- Village minier type (branche NPC) : 213 actifs, 25 enfants, 7 retraités, 5 réfugiés. Avec 10 %
  d'enfants, un tel village **ne se renouvelle probablement pas seul** : il vit d'arrivées. Les villes
  n'étant pas simulées, il faut un réglage **« extérieur »** (arrivées et départs hors du graphe).

## 4. Où mettre le moteur

**Module `population` dans `universesimulator`** : cœur générique (lieux, stades de vie, horloge, tirages,
notables) et adaptateur « citoyens ». Le service a déjà les villages, les routes, les stocks et le tick.

- Un **lieu** est identifié par l'UUID de son **POI**. Aujourd'hui c'est le village ; plus tard, un
  quartier sera un POI rattaché à sa ville. Les cohortes ne changeront pas de forme.
- À prévoir pour les villes, pas maintenant : l'import ne lit que les `poi_village` ayant un dépôt.

## 5. Réglages (phase 0)

Même mécanisme que les profils existants du fichier monde : **défaut → type de village → exception par
village**, modifiables à chaud par l'API admin. Chaque réglage a une valeur provisoire **neutre**.

| Groupe | Réglages |
|---|---|
| Temps | durée réelle d'un an démographique, pas de calcul, plafond de rattrapage, marche / arrêt |
| Stades de vie | durée enfant / adulte / âgé, gestation, répartition de départ |
| Naissances | taux de base, poids de la nourriture, poids de la prospérité |
| Morts | taux par stade, maladie, famine, accidents par type de village |
| Migrations | taux, attrait de la prospérité, distance maximale, arrivées / départs extérieurs |
| Prospérité | poids de chaque indicateur (stock par rapport à la cible, fonds communal…) |
| Notables | part de départ, **probabilité d'hériter du statut** (1 par défaut : un parent suffit), mutation |
| Succession | part aux héritiers, part à la commune |
| Couplage | **la population agit sur l'économie : oui / non** (non au départ) |

**Règle :** un facteur dont la ressource n'existe pas vaut **1 (neutre)**. Sans nourriture dans l'économie,
personne ne meurt de faim. Le jour où elle arrive, le facteur s'active par réglage.

**Nourriture (arrivée annoncée) :** à son ajout, garder en base le taux **pour mille habitants** et non le taux
déjà multiplié, sinon la consommation ne suivra pas la population (§1). La branche NPC a déjà un
catalogue et des budgets d'eau et de nourriture (`npc/design/food`, `npc/design/village`) à réutiliser.

## 6. Phases

### Phase 0 — Réglages, horloge, mesure (`universesimulator`)
- Réglages du §5, horloge démographique distincte de `SIM_TIME_SCALE`.
- Compteurs : population et notables par village, durée de l'étape. Les exposer via la branche
  `feat/service-metrics` (`/metrics` des services), éteint par défaut en dev, sans alerte.

### Phase 1 — Démographie en **mode observation** (`universesimulator`, `adminpanel`)
- Cohortes (lieu × stade → effectif), initialisées une fois depuis `villages.population`, historique.
- Étape du tick : vieillissement, naissances, morts, migrations sur `travel_routes`.
- **Tirages aléatoires, pas de fractions** : un village de 250 a environ 3 naissances **par jour**, soit 0,01
  par tick de 5 min. Un pas horaire suffit. Graine enregistrée pour rejouer une expérience.
- La population **n'agit pas encore** sur l'économie : on observe des semaines simulées en accéléré.
- Puis couplage par réglage : taux et seuils suivent la population. **Attention : cela change la demande
  d'or, les prix et les missions des joueurs**, donc à activer en dev d'abord.

### Phase 2 — Notables, généalogie, succession (`universesimulator`)
- Table `notables` (lieu, dates, traits, apparence, deux parents, patrimoine) ; ancêtres par les parents.
- Règles validées : un parent suffit, partage égal, part d'un héritier mort redistribuée, sans héritier →
  commune, pas de rétrogradation.
- **Patrimoine (décidé) : une part de la caisse du village** (§6 bis). En observation, la caisse n'est qu'un
  nombre, avec les mêmes règles ; elle devient un vrai compte quand on active le réglage.

### Phase 3 — Faits pour le jeu (`universesimulator`)
- Lecture interne : effectifs, répartition par heure, graine d'identité, humeur du village.
- Événements entrants par lots, idempotents, selon le modèle existant `PUT /machines` / `PUT /damages` :
  le **serveur de jeu** appelle, universesimulator répond.

### Phase 4 — Incarnation (`DyingStar`, client du cluster NPC) — la plus risquée
- **Foule de fond, côté client Godot**, calculée depuis la graine et l'heure : zéro réseau. Le serveur
  doit pouvoir refaire le **même calcul** pour vérifier avec qui un joueur interagit.
- **Réactions simples (s'écarter, fuir) : aussi côté client**, à partir d'un seul événement. La v1 les mettait
  sur le serveur de zone : chaque figurant y deviendrait un objet répliqué par Horizon.
- **PNJ incarnés : très peu.** Limites relevées dans le code et ses notes de mesure :
  `max_players_per_village = 50` (les PNJ arrivent par la même voie que les joueurs) ; serveur tombé à
  20 tps avec 238 joueurs, PNJ compris ; un PNJ est une scène de joueur complète.
- **Lieu d'apparition, sans toucher à Horizon :** Horizon choisit le village d'un **nouveau** PNJ, mais son
  logement **ne change plus ensuite** (`spawn_appartment_id`). On associe donc le notable **après**
  l'arrivée : le PNJ apparaît, on regarde dans quel village il loge, et on lui donne un notable de ce village.
- **Identité :** l'identifiant d'un PNJ vient de Keycloak. Il faut une **correspondance notable ↔ PNJ**.
- Biens physiques lootables : posés par le serveur de jeu, sur réponse de universesimulator.

### Plus tard
Villes et quartiers (POI), faune et prédation, testament.

## 6 bis. L'argent : une caisse par village

**Invariant à contrôler à chaque pas :** somme des parts (notables + une part globale pour les anonymes)
= solde réel de la caisse. Un écart est une erreur visible, pas une dérive silencieuse.

| Événement | Effet | Opérations réelles |
|---|---|---|
| Salaires | ARES → caisse, somme globale par période | 1 par village |
| Achats (nourriture…) | caisse → ARES, somme globale par période | 1 par village |
| Héritage | les parts changent de propriétaire | aucune |
| Décès sans héritier | caisse → trésorerie de la commune | 1 |
| Migration | caisse → caisse, regroupée par période | 1 par couple de villages |
| Incarnation | caisse → compte du notable | 1 |
| Retour en simulation, ou mort incarné | compte du notable → caisse, puis succession | 1 |

- **Environ 118 caisses** au lieu de 65 000 comptes. L'incarnation déplace l'argent, elle n'en crée pas.
- **Caisse séparée de la trésorerie de la commune** : celle-ci peut être dépensée par un office ayant
  `manage_treasury` (un joueur maire, par exemple). La caisse serait un détenteur `npc` d'economie, avec un
  UUID propre au village : aucun changement de schéma. Effet de bord : elle apparaîtra dans le classement
  des PNJ les plus riches des statistiques admin.
- **À écrire dans universesimulator** : méthodes du client economie pour un portefeuille `npc`, portefeuille
  de chaque commune (seul celui de la fédération est créé aujourd'hui).
- **Virement = débit puis crédit**, chacun avec sa clé d'idempotence (`externalId`) : un virement interrompu
  doit être terminé au tick suivant.
- **L'argent doit circuler.** Des salaires sans dépenses gonflent les caisses, et ARES crée de la monnaie pour
  payer (`mintBatch`, plafond `mintCeiling`). **Salaires réels à zéro tant que la nourriture n'est pas là**
  pour les équilibrer.
- **Mise en route :** le montant de départ des caisses vient de la trésorerie d'ARES ; il est réglable.

## 7. Qui change quoi

Vue d'ensemble ; le détail par fichier est au §10.

| Dépôt / service | Changement | Phase |
|---|---|---|
| **universesimulator** | presque tout : réglages, horloge, cohortes, notables, API | 0 à 3 |
| **adminpanel** | écran des réglages et des courbes | 1 |
| **DyingStar (Godot)** | foule de fond, réactions, vérification serveur, biens au sol | 4 |
| **npc** (client du cluster, sur `develop`) | lire les notables, les incarner | 4 |
| **npc** (gateway) | un acte « changer d'apparence » ; son plafond par jeton existe déjà | 4 |
| **economie, inventory** | rien (détenteur `npc` déjà présent, utilisé aussi pour les caisses) | — |
| **kubernetes / keycloak** | variables du service ; droits à vérifier si de nouveaux appels | 0, 4 |
| **persistence** | rien pour les villages ; POI de quartiers plus tard | villes |
| **horizonserver** | rien à modifier ; **charge à mesurer** en phase 4 | 4 |
| **social** | pourvoir un poste de tête **vacant** par un PNJ : impossible aujourd'hui, `transferPoliticalHead` exige le titulaire actuel et les communes sont créées sans tête | 4 |
| **mission, resourcesDynamic, monitoring** | rien | — |

## 8. Risques

1. **« La performance est la seule limite » ne freinera pas les notables.** Avec un parent suffisant et des
   couples au hasard, 1 % de notables devient environ 28 % en 5 générations et 92 % en 8, soit **7 mois réels** à
   27 jours par génération. 65 000 lignes ne coûtent presque rien en base : la machine tiendra, mais
   **« notable » ne voudra plus rien dire**. D'où le réglage « probabilité d'hériter du statut ».
2. **Incarnation** (phase 4) : corps de PNJ, plafond par village, lieu d'apparition.
3. **Couplage avec l'économie réelle** des joueurs : d'où le mode observation.
4. **Échelle de temps visible :** dans le jeu, 1 h réelle = 1 h de jeu et le jour dure 25 h. Avec 1 an = 1 jour, un
   enfant devient adulte en moins de 3 semaines de jours affichés. À faire valider par le lore.
5. **Contenu réel seulement :** règle posée pour les PNJ (pas de faim ni de métier fictif). Le moteur peut
   être générique, mais le joueur ne doit voir que ce que le jeu a vraiment.

## 9. Questions ouvertes

Les règles de la première itération sont complètes. Reste, sans bloquer les phases 0 à 2 :

1. **Nourriture** : qui l'ajoute, quand, et à quel prix ? Elle fixe les dépenses en face des salaires.

Les ADR `services/docs/adr/0002` à `0010` cités par la branche NPC restent introuvables (l'utilisateur ne sait
plus où ils sont) : s'appuyer sur `npc/design/`, qui en reprend les chiffres.

Ordre conseillé : voir §10.7. Un ADR par phase, au moment de l'engager.

## 10. Impact technique par dépôt

Taille indicative : **P** (quelques fichiers), **M** (plusieurs modules), **G** (chantier). « Nouveau » = à créer ;
les noms des nouveaux fichiers sont des propositions.

### 10.1 `services/universesimulator` (Rust) — G, phases 0 à 3

| Fichier | Changement |
|---|---|
| `migrations/0019_population.sql` (nouveau ; **0018 est déjà prise** par `0018_crate_load_kg.sql`) | réglages (portée : défaut / type / village), cohortes (lieu × stade), état de l'horloge et graine, historique quotidien |
| `migrations/0020_notables.sql` (nouveau) | notables, parents, traits, part de caisse, postes ; caisses ; virements en cours ; incarnations |
| `src/population/` (nouveau) | `settings`, `clock`, `vital` (naissances, morts, âge), `migration`, `notables`, `succession`, `funds`, `posts`. Calcul pur, sans base ni réseau, donc testable et réutilisable pour la faune |
| `src/db/population.rs` (nouveau) | lecture et écriture ; `src/db/mod.rs` |
| `src/simulation/mod.rs` | nouvelle étape **avant** `flows::apply`, sous le verrou existant. Comme les autres étapes : une erreur va dans `report.error` et n'arrête pas le tick. Champs ajoutés à `TickReport` |
| `src/simulation/flows.rs`, `planner.rs`, `src/import/mod.rs`, `src/db/world.rs` | **couplage** : stocker le taux et le seuil pour mille, les multiplier au tick. Aujourd'hui multipliés une fois à l'import |
| `src/clients/{mod,live,fake}.rs` | portefeuille `npc` (créer, lire, créditer, débiter) pour les caisses |
| `src/routes/population.rs` (nouveau), `src/routes/mod.rs`, `openapi.yaml` | voir ci-dessous |
| `src/config.rs` | seulement marche / arrêt ; les autres réglages sont en base, modifiables à chaud |
| `src/tests.rs` | un village sur plusieurs générations, invariant des caisses, reprise après coupure |

Routes à ajouter :

| Route | Appelant | Phase |
|---|---|---|
| `GET` / `PUT /api/admin/population/settings`, `GET …/history`, `…/notables` | panel | 1-2 |
| `GET /api/villages/{id}/population` (effectifs par stade, graine, part au travail par heure) | **client du jeu** | 3 |
| `PUT /api/internal/population/presence` (villages où il y a des joueurs) | serveur Godot | 3 |
| `GET /api/internal/population/embodiments`, `PUT …/{id}` (qui incarner, où en est-on) | client du cluster NPC | 4 |

Points d'attention : un village inactif (`active = false`) est gelé ; `villages.population` n'est lue qu'à
l'initialisation ; le pas est d'une heure, rejoué au plus 24 fois (`MAX_ELAPSED_H`).

### 10.2 Client Godot (`DyingStar`) — G, phase 4 (prototype possible plus tôt)

**Bonne nouvelle : l'essentiel des briques existe.**

| Besoin | Déjà là |
|---|---|
| Même heure sur toutes les machines | `Globals.reference_time()` |
| Même personne pour la même graine | `CharacterAppearance.from_uuid()` (identique sur chaque machine), avec l'âge : rides, cheveux gris |
| Un figurant sans réseau ni physique, animation en pause hors écran | `levels/menu_stage/mannequin.gd` (scène du menu) |
| Appeler le simulateur depuis le client | `player_services.gd` (`SERVICE_SIMULATOR`, déjà utilisé pour le marché et les pannes) |
| Mesurer le coût | `test/perf/remote_players_bench.gd`, `--village-bench` |

| Fichier | Changement |
|---|---|
| `scenes/globals/player_services.gd` | `village_population(id)` |
| `scenes/_universe/characters/crowd/crowd_plan.gd` (nouveau) | **fonction pure** : (village, graine, n° du citoyen, heure) → lieu, activité, position. Partagée par le client et le serveur |
| `…/crowd/village_crowd.gd`, `crowd_citizen.tscn` (nouveaux) | affiche les figurants proches, inspirés du mannequin ; réactions locales (s'écarter, saluer) |
| `…/urban/poi_villages.gd` | côté client, créer la foule du village (aujourd'hui `_ready` s'arrête là si on n'est pas serveur) |
| `…/urban/villages/ares_village_mining`, `…/cities/ares_city_factory` | points de présence et chemins, dans un **fichier à part** : seul le serveur lit la scène du village, le client n'en reçoit que les objets réseau |
| Réglages graphiques | densité de foule, jusqu'à « aucune » |
| `test/unit/`, `test/perf/` | même résultat sur deux machines ; banc de 50 à 200 figurants |

Difficultés repérées :
- **Pas de chemins côté client** : `NpcNavCache` n'existe que sur le serveur. La foule suit des chemins dessinés à
  la main ; elle ne cherche pas sa route.
- **Collisions (oubli relevé par l'utilisateur)** : voir §10.9. Un figurant purement client se traverse.
- **Pas de sol en collision sur le client** (`planet_terrain.gd` : seul le serveur la construit). On ne peut donc pas
  poser un figurant par un rayon vers le sol : hauteur calculée par les fonctions du terrain
  (`surface_point_for_direction`), ou écrite dans les points du village, surtout à l'intérieur des bâtiments.
- **Coût des corps** : chaque apparence est un maillage fabriqué puis gardé en mémoire. Partir d'un **petit nombre
  d'apparences partagées** (par exemple 20 à 30), à régler après mesure. Avant cela, aucun chiffre de densité
  n'est fiable.
- **Pas d'enfants** : tous les corps du jeu sont adultes (18 ans minimum, `set_appearance` refuse le reste). Les
  enfants existent donc dans la simulation mais **ne sont pas affichés**.
- Règles du dépôt : info-bulle sur chaque `@export`, pas de classe de gameplay dans un autoload, tests GUT.

### 10.3 Serveur Godot (même dépôt) — P à M, phases 3-4

| Fichier | Changement |
|---|---|
| `server/village_population.gd` (nouveau) | sur le modèle de `server/machine_breakdowns.gd` : dit au simulateur quels villages ont des joueurs |
| `server/mission_heartbeat.gd` | l'appeler toutes les 60 s par `usim_internal` (jeton et adresse déjà en place) |
| `scenes/player/player_server.gd` | plus tard : vérifier avec `crowd_plan.gd` le figurant auquel un joueur parle ; poser les biens d'un mort |

Le serveur **ne crée aucun figurant en objet réseau** : c'est ce qui protège ses performances et Horizon. Il peut en
revanche poser des **obstacles invisibles** pour les figurants immobiles (§10.9).

### 10.4 `services/npc` (sur `develop`, branche fusionnée) — M, phase 4

| Partie | Changement |
|---|---|
| Client du cluster, `src/client/` | nouveau module : lit les incarnations demandées, déclare ou connecte les PNJ, note leur village d'arrivée, fait l'association |
| `src/client/definition.rs`, `brain.rs` | caractère du notable → `traits`, métier → gabarit existant |
| `src/client/store.rs` | correspondance notable ↔ PNJ |
| Gateway, `src/gateway/act.rs` + `control.rs` | **un acte à ajouter : changer d'apparence** (le jeu sait déjà le faire, la gateway ne le relaie pas). `Rename` existe, limité à une fois par jour |
| Accès au simulateur | sur `develop`, `src/client/` ne contient aucun appel à universesimulator (relu 2026-12-12) ; `config.rs` garde un compte `svc-npc` qui y lit encore, hérité de l'ancien service : il faut **un compte de service propre au client**, sans passer par la gateway (elle ne porte pas de données) |

- **« Personnage fixe » = la même personne à chaque visite, et non connectée en permanence.** Trois par
  village × 120 villages = 360 sessions pour des villages vides. Elle se connecte quand des joueurs arrivent.
- **Le nom :** plus simple que le PNJ **garde le sien** et que le notable le prenne à sa première incarnation ;
  personne ne l'a vu avant.
- Un PNJ occupe un logement du village, comme un joueur.

### 10.5 Autres dépôts

| Dépôt | Changement | Taille | Phase |
|---|---|---|---|
| **adminpanel** | `packages/contracts` (`make contracts-update SERVICE=universesimulator`), `apps/bff/src/routes/universesimulator.ts`, onglet dans `SimulationPage.tsx`, graphique `TrendChart` existant, textes `fr` / `en`. Droits `simulation.view` / `simulation.manage` déjà là. **Claude n'y commite pas** | M | 1-2 |
| **services/social** | route interne pour nommer un PNJ à un poste de tête vacant ; `openapi.yaml` | P | 4 |
| **kubernetes** | `service-universesimulator/values-*.yaml` (marche / arrêt) ; `keycloak-managed` : compte de service du client NPC et droit de lire / écrire les incarnations, **dans les fichiers dev et dans le chart** | P | 0, 4 |
| **services/economie, inventory, persistence, mission, weather, resourcesDynamic** | rien | — | — |
| **horizonserver** | **rien à modifier.** L'humeur d'un village pourrait un jour être une propriété de `poi_village` (fichier JSON, présent dans Horizon et dans le jeu), mais le client peut la lire par l'API | — | — |

La propriété `population` de `poi_village` est déjà envoyée aux clients. **Ne pas y écrire la population
vivante** : elle finirait dans persistence, que le simulateur relit comme valeur de départ.

### 10.6 Trajet des données

```
universesimulator ──GET /api/villages/{id}/population──▶ client Godot ──▶ foule de fond (aucun réseau ensuite)
        ▲  │
        │  └──embodiments──▶ client du cluster NPC ──▶ gateway NPC ──▶ Horizon ──▶ PNJ incarné
        └──PUT presence── serveur Godot
```

### 10.7 Lots de livraison

| Lot | Contenu | Dépôts | Visible en jeu |
|---|---|---|---|
| 1 | réglages, horloge, cohortes, historique, en observation | universesimulator | non |
| 2 | écran de démographie | adminpanel | non |
| 3 | notables, généalogie, succession, caisses simulées | universesimulator, adminpanel | non |
| 4 | **prototype de foule** avec un effectif fixe, et sa mesure | DyingStar | en test |
| 5 | foule reliée à la vraie population | universesimulator, DyingStar | **oui** |
| 6 | couplage avec l'économie, caisses réelles (avec la nourriture) | universesimulator | prix, missions |
| 7 | PNJ incarnés, maires | npc, social, kubernetes, DyingStar | **oui** |

Le lot 4 ne dépend de rien : il peut partir **en parallèle du lot 1**, et c'est lui qui dira combien de figurants le
jeu supporte. Le lot 7 n'attend plus la fusion de `feat/npc-llm-harness` (faite) : il dépend du lot 3 et de l'acte « apparence ».

#### Ordre des branches (validé 2026-12-12)

Principe : figer d'abord ce que plusieurs morceaux consomment (schéma de base, taux pour mille, contrat d'API,
fonction pure `crowd_plan`), pour ne rien réécrire ensuite.

| # | Branche | Contenu | Dépend de |
|---|---|---|---|
| 0 | `feat/pop-contract` (universesimulator) | `openapi.yaml` complet, migrations `0019` et `0020` complètes, taux **pour mille** en base (`flows`, `planner`, `import`) | — |
| 1 | `feat/pop-engine` | `src/population/` en calcul pur, étape du tick en observation, métriques | 0 |
| 2 | `feat/pop-notables` | notables, généalogie, succession, caisses simulées | 1 |
| 3 | `feat/pop-facts-api` | routes population et présence, client economie (portefeuille `npc`) | 2 |
| 4 | `feat/pop-adminpanel` | écran des réglages et courbes (à commiter par l'utilisateur) | 0, en parallèle de 1-3 |
| 5 | `feat/crowd-prototype` (DyingStar) | `crowd_plan.gd` pur, foule à effectif fixe, banc de mesure, collisions §10.9 | rien : peut démarrer avec 0 |
| 6 | `feat/crowd-live` | foule reliée à la vraie population, `village_population.gd` | 3 et 5 |
| 7 | `feat/pop-coupling` | couplage économie, caisses réelles (dev d'abord) | 2, et la nourriture |
| 8 | `feat/npc-embodiment` (npc, social, kubernetes) | incarnation, maires, acte « apparence » (absent de `gateway/`, à ajouter), compte de service | 3 |

**Avancement (2026-12-12), branches locales non poussées, empilées dans services :**
`feat/pop-contract` → `feat/pop-engine` → `feat/pop-notables` (= `feat/pop-facts-api`) → `feat/pop-coupling` →
`feat/npc-embodiment` → `feat/social-appoint-head` ; `feat/crowd-prototype` dans DyingStar.
- 0 fait : migrations `0019` à `0022`, taux pour mille (`village_flows.per_thousand`, taux effectif à la lecture).
- 1 fait : `src/population/` pur, étape du tick, API admin (état, réglages, historique), éteint par défaut.
- 2 fait : notables fondés avec les premières cohortes, morts, naissances, héritage, caisses en parts, postes (maire,
  marchand) vacants puis retirés au sort ; le tout branché au tick et testé sur une vraie base.
- 3 fait : `GET /villages/{id}/population` (nombres et graine), `PUT /internal/population/presence`.
- 7 en partie : `couple_economy` fait suivre les flux pour mille à la population vivante (réglage par défaut seulement).
  Reste : seuils (`policies`), caisses réelles côté economie, nourriture.
- 8 en partie : API d'incarnation côté simulateur, route sociale pour pourvoir une tête vacante, et le module du
  client NPC (`client/embodiment.rs` : déclare un PNJ par notable, le joue, le rend à la mort ; 4 tests purs).
  Le notable prend le visage du PNJ (`appearance_uuid` := id du PNJ à l'incarnation) : l'acte `set_appearance` de la
  gateway existe mais ne sert pas. **Pas testé de bout en bout** (gateway + Horizon) ; le village d'arrivée n'est pas
  relevé. Le compte de service `svc-npc-client`
  est déclaré dans `kubernetes` (branche `feat/npc-usim-client` : Keycloak dev et chart, câblage du chart `service-npc`,
  coupé tant que `clusterClient.usim.enabled` est faux) ; les écritures `presence` et `embodiments` de universesimulator
  exigent désormais `usim:write`. Le maire incarné est nommé chef de l'entité politique de son village : le client lit
  `GET /api/internal/villages/{id}` (champ `politicalEntityId`, le lien existait déjà côté simulateur), ajoute le PNJ
  comme membre puis appelle `appoint-head` de `social` (`NPC_SOCIAL_URL`) ; un conflit (poste déjà tenu) vaut « réglé »,
  jamais remplacé ; échec = nouvel essai 5 min plus tard. **Pas testé de bout en bout** (il faut un `social` réel et un
  profil social du PNJ). Décision du 2026-12-12 pour le lien **carte du PNJ → village du simulateur** (pénuries et prix
  comme faits du monde) : par le **nom**, refus si 0 ou 2 correspondances ; pas encore écrit.
- 5 en partie : `CrowdPlan` pur + tests GUT (non lancés).
- **Vérifié** : `cargo test` complet de universesimulator (141 tests) et de npc (655), vitest de social (55), contre un
  Postgres jetable dans le cluster k3d (namespace `usim-test`). **Non vérifié : les tests GUT** (Godot glibc, conteneur
  Alpine/musl, lancement via un chargeur glibc refusé).
- **Performance Godot (décision 2026-12-12) :** ce qui coûtera (positions de N figurants à chaque image) s'écrit en
  **C#**, sur le modèle des jumeaux existants (`CharpyContactsNative`, `TileFrameNative`) : `CrowdPlan` reste la
  référence GDScript, un jumeau `CrowdPlanNative` calcule un lot entier d'un coup, et un test vérifie qu'ils
  donnent les mêmes positions. À écrire **après** la mesure du prototype.
- Reste, dépend de Godot : 5 (scène, mesure, collisions), 6 (foule reliée à la population, `village_population.gd`).
  Reste, hors de ma portée : 4 (adminpanel, à commiter par l'utilisateur).

Un ADR par phase, au moment de l'engager.

## 10. Impact technique par dépôt

Taille indicative : **P** (quelques fichiers), **M** (plusieurs modules), **G** (chantier). « Nouveau » = à créer ;
les noms des nouveaux fichiers sont des propositions.

### 10.1 `services/universesimulator` (Rust) — G, phases 0 à 3

| Fichier | Changement |
|---|---|
| `migrations/0019_population.sql` (nouveau ; **0018 est déjà prise** par `0018_crate_load_kg.sql`) | réglages (portée : défaut / type / village), cohortes (lieu × stade), état de l'horloge et graine, historique quotidien |
| `migrations/0020_notables.sql` (nouveau) | notables, parents, traits, part de caisse, postes ; caisses ; virements en cours ; incarnations |
| `src/population/` (nouveau) | `settings`, `clock`, `vital` (naissances, morts, âge), `migration`, `notables`, `succession`, `funds`, `posts`. Calcul pur, sans base ni réseau, donc testable et réutilisable pour la faune |
| `src/db/population.rs` (nouveau) | lecture et écriture ; `src/db/mod.rs` |
| `src/simulation/mod.rs` | nouvelle étape **avant** `flows::apply`, sous le verrou existant. Comme les autres étapes : une erreur va dans `report.error` et n'arrête pas le tick. Champs ajoutés à `TickReport` |
| `src/simulation/flows.rs`, `planner.rs`, `src/import/mod.rs`, `src/db/world.rs` | **couplage** : stocker le taux et le seuil pour mille, les multiplier au tick. Aujourd'hui multipliés une fois à l'import |
| `src/clients/{mod,live,fake}.rs` | portefeuille `npc` (créer, lire, créditer, débiter) pour les caisses |
| `src/routes/population.rs` (nouveau), `src/routes/mod.rs`, `openapi.yaml` | voir ci-dessous |
| `src/config.rs` | seulement marche / arrêt ; les autres réglages sont en base, modifiables à chaud |
| `src/tests.rs` | un village sur plusieurs générations, invariant des caisses, reprise après coupure |

Routes à ajouter :

| Route | Appelant | Phase |
|---|---|---|
| `GET` / `PUT /api/admin/population/settings`, `GET …/history`, `…/notables` | panel | 1-2 |
| `GET /api/villages/{id}/population` (effectifs par stade, graine, part au travail par heure) | **client du jeu** | 3 |
| `PUT /api/internal/population/presence` (villages où il y a des joueurs) | serveur Godot | 3 |
| `GET /api/internal/population/embodiments`, `PUT …/{id}` (qui incarner, où en est-on) | client du cluster NPC | 4 |

Points d'attention : un village inactif (`active = false`) est gelé ; `villages.population` n'est lue qu'à
l'initialisation ; le pas est d'une heure, rejoué au plus 24 fois (`MAX_ELAPSED_H`).

### 10.2 Client Godot (`DyingStar`) — G, phase 4 (prototype possible plus tôt)

**Bonne nouvelle : l'essentiel des briques existe.**

| Besoin | Déjà là |
|---|---|
| Même heure sur toutes les machines | `Globals.reference_time()` |
| Même personne pour la même graine | `CharacterAppearance.from_uuid()` (identique sur chaque machine), avec l'âge : rides, cheveux gris |
| Un figurant sans réseau ni physique, animation en pause hors écran | `levels/menu_stage/mannequin.gd` (scène du menu) |
| Appeler le simulateur depuis le client | `player_services.gd` (`SERVICE_SIMULATOR`, déjà utilisé pour le marché et les pannes) |
| Mesurer le coût | `test/perf/remote_players_bench.gd`, `--village-bench` |

| Fichier | Changement |
|---|---|
| `scenes/globals/player_services.gd` | `village_population(id)` |
| `scenes/_universe/characters/crowd/crowd_plan.gd` (nouveau) | **fonction pure** : (village, graine, n° du citoyen, heure) → lieu, activité, position. Partagée par le client et le serveur |
| `…/crowd/village_crowd.gd`, `crowd_citizen.tscn` (nouveaux) | affiche les figurants proches, inspirés du mannequin ; réactions locales (s'écarter, saluer) |
| `…/urban/poi_villages.gd` | côté client, créer la foule du village (aujourd'hui `_ready` s'arrête là si on n'est pas serveur) |
| `…/urban/villages/ares_village_mining`, `…/cities/ares_city_factory` | points de présence et chemins, dans un **fichier à part** : seul le serveur lit la scène du village, le client n'en reçoit que les objets réseau |
| Réglages graphiques | densité de foule, jusqu'à « aucune » |
| `test/unit/`, `test/perf/` | même résultat sur deux machines ; banc de 50 à 200 figurants |

Difficultés repérées :
- **Pas de chemins côté client** : `NpcNavCache` n'existe que sur le serveur. La foule suit des chemins dessinés à
  la main ; elle ne cherche pas sa route.
- **Collisions (oubli relevé par l'utilisateur)** : voir §10.9. Un figurant purement client se traverse.
- **Pas de sol en collision sur le client** (`planet_terrain.gd` : seul le serveur la construit). On ne peut donc pas
  poser un figurant par un rayon vers le sol : hauteur calculée par les fonctions du terrain
  (`surface_point_for_direction`), ou écrite dans les points du village, surtout à l'intérieur des bâtiments.
- **Coût des corps** : chaque apparence est un maillage fabriqué puis gardé en mémoire. Partir d'un **petit nombre
  d'apparences partagées** (par exemple 20 à 30), à régler après mesure. Avant cela, aucun chiffre de densité
  n'est fiable.
- **Pas d'enfants** : tous les corps du jeu sont adultes (18 ans minimum, `set_appearance` refuse le reste). Les
  enfants existent donc dans la simulation mais **ne sont pas affichés**.
- Règles du dépôt : info-bulle sur chaque `@export`, pas de classe de gameplay dans un autoload, tests GUT.

### 10.3 Serveur Godot (même dépôt) — P à M, phases 3-4

| Fichier | Changement |
|---|---|
| `server/village_population.gd` (nouveau) | sur le modèle de `server/machine_breakdowns.gd` : dit au simulateur quels villages ont des joueurs |
| `server/mission_heartbeat.gd` | l'appeler toutes les 60 s par `usim_internal` (jeton et adresse déjà en place) |
| `scenes/player/player_server.gd` | plus tard : vérifier avec `crowd_plan.gd` le figurant auquel un joueur parle ; poser les biens d'un mort |

Le serveur **ne crée aucun figurant en objet réseau** : c'est ce qui protège ses performances et Horizon. Il peut en
revanche poser des **obstacles invisibles** pour les figurants immobiles (§10.9).

### 10.4 `services/npc` (sur `develop`, branche fusionnée) — M, phase 4

| Partie | Changement |
|---|---|
| Client du cluster, `src/client/` | nouveau module : lit les incarnations demandées, déclare ou connecte les PNJ, note leur village d'arrivée, fait l'association |
| `src/client/definition.rs`, `brain.rs` | caractère du notable → `traits`, métier → gabarit existant |
| `src/client/store.rs` | correspondance notable ↔ PNJ |
| Gateway, `src/gateway/act.rs` + `control.rs` | **un acte à ajouter : changer d'apparence** (le jeu sait déjà le faire, la gateway ne le relaie pas). `Rename` existe, limité à une fois par jour |
| Accès au simulateur | sur `develop`, `src/client/` ne contient aucun appel à universesimulator (relu 2026-12-12) ; `config.rs` garde un compte `svc-npc` qui y lit encore, hérité de l'ancien service : il faut **un compte de service propre au client**, sans passer par la gateway (elle ne porte pas de données) |

- **« Personnage fixe » = la même personne à chaque visite, et non connectée en permanence.** Trois par
  village × 120 villages = 360 sessions pour des villages vides. Elle se connecte quand des joueurs arrivent.
- **Le nom :** plus simple que le PNJ **garde le sien** et que le notable le prenne à sa première incarnation ;
  personne ne l'a vu avant.
- Un PNJ occupe un logement du village, comme un joueur.

### 10.5 Autres dépôts

| Dépôt | Changement | Taille | Phase |
|---|---|---|---|
| **adminpanel** | `packages/contracts` (`make contracts-update SERVICE=universesimulator`), `apps/bff/src/routes/universesimulator.ts`, onglet dans `SimulationPage.tsx`, graphique `TrendChart` existant, textes `fr` / `en`. Droits `simulation.view` / `simulation.manage` déjà là. **Claude n'y commite pas** | M | 1-2 |
| **services/social** | route interne pour nommer un PNJ à un poste de tête vacant ; `openapi.yaml` | P | 4 |
| **kubernetes** | `service-universesimulator/values-*.yaml` (marche / arrêt) ; `keycloak-managed` : compte de service du client NPC et droit de lire / écrire les incarnations, **dans les fichiers dev et dans le chart** | P | 0, 4 |
| **services/economie, inventory, persistence, mission, weather, resourcesDynamic** | rien | — | — |
| **horizonserver** | **rien à modifier.** L'humeur d'un village pourrait un jour être une propriété de `poi_village` (fichier JSON, présent dans Horizon et dans le jeu), mais le client peut la lire par l'API | — | — |

La propriété `population` de `poi_village` est déjà envoyée aux clients. **Ne pas y écrire la population
vivante** : elle finirait dans persistence, que le simulateur relit comme valeur de départ.

### 10.6 Trajet des données

```
universesimulator ──GET /api/villages/{id}/population──▶ client Godot ──▶ foule de fond (aucun réseau ensuite)
        ▲  │
        │  └──embodiments──▶ client du cluster NPC ──▶ gateway NPC ──▶ Horizon ──▶ PNJ incarné
        └──PUT presence── serveur Godot
```

### 10.7 Lots de livraison

| Lot | Contenu | Dépôts | Visible en jeu |
|---|---|---|---|
| 1 | réglages, horloge, cohortes, historique, en observation | universesimulator | non |
| 2 | écran de démographie | adminpanel | non |
| 3 | notables, généalogie, succession, caisses simulées | universesimulator, adminpanel | non |
| 4 | **prototype de foule** avec un effectif fixe, et sa mesure | DyingStar | en test |
| 5 | foule reliée à la vraie population | universesimulator, DyingStar | **oui** |
| 6 | couplage avec l'économie, caisses réelles (avec la nourriture) | universesimulator | prix, missions |
| 7 | PNJ incarnés, maires | npc, social, kubernetes, DyingStar | **oui** |

Le lot 4 ne dépend de rien : il peut partir **en parallèle du lot 1**, et c'est lui qui dira combien de figurants le
jeu supporte. Le lot 7 n'attend plus la fusion de `feat/npc-llm-harness` (faite) : il dépend du lot 3 et de l'acte « apparence ».

#### Ordre des branches (validé 2026-12-12)

Principe : figer d'abord ce que plusieurs morceaux consomment (schéma de base, taux pour mille, contrat d'API,
fonction pure `crowd_plan`), pour ne rien réécrire ensuite.

| # | Branche | Contenu | Dépend de |
|---|---|---|---|
| 0 | `feat/pop-contract` (universesimulator) | `openapi.yaml` complet, migrations `0019` et `0020` complètes, taux **pour mille** en base (`flows`, `planner`, `import`) | — |
| 1 | `feat/pop-engine` | `src/population/` en calcul pur, étape du tick en observation, métriques | 0 |
| 2 | `feat/pop-notables` | notables, généalogie, succession, caisses simulées | 1 |
| 3 | `feat/pop-facts-api` | routes population et présence, client economie (portefeuille `npc`) | 2 |
| 4 | `feat/pop-adminpanel` | écran des réglages et courbes (à commiter par l'utilisateur) | 0, en parallèle de 1-3 |
| 5 | `feat/crowd-prototype` (DyingStar) | `crowd_plan.gd` pur, foule à effectif fixe, banc de mesure, collisions §10.9 | rien : peut démarrer avec 0 |
| 6 | `feat/crowd-live` | foule reliée à la vraie population, `village_population.gd` | 3 et 5 |
| 7 | `feat/pop-coupling` | couplage économie, caisses réelles (dev d'abord) | 2, et la nourriture |
| 8 | `feat/npc-embodiment` (npc, social, kubernetes) | incarnation, maires, acte « apparence » (absent de `gateway/`, à ajouter), compte de service | 3 |

**Avancement (2026-12-12), branches locales non poussées, empilées dans services : `feat/pop-contract` →
`feat/pop-engine` → `feat/pop-notables` ; `feat/crowd-prototype` dans DyingStar.**
- 0 fait : migrations `0019` / `0020`, taux pour mille (`village_flows.per_thousand`, taux effectif calculé à la lecture).
- 1 fait : `src/population/` pur (33 tests), étape du tick, API admin (état, réglages, historique), éteint par défaut.
- 2 en partie : règles pures de succession, caisses (invariant, clés) et postes ; **pas encore branchées au tick**.
- 5 en partie : `CrowdPlan` pur + tests GUT ; ni scène ni mesure.
- **Vérifié (2026-12-12)** : `cargo test` complet (132 tests) contre un Postgres jetable dans le cluster k3d
  (namespace `usim-test`, pod `pg`, port-forward) ; migrations `0019` / `0020` comprises.
- **Non vérifié : les tests GUT** (le Godot du workspace est un binaire glibc, le conteneur est Alpine/musl, sans
  `/lib64/ld-linux-x86-64.so.2` ni .NET).
- **Performance Godot (décision 2026-12-12) :** ce qui coûtera (positions de N figurants à chaque image) s'écrit en
  **C#**, sur le modèle des jumeaux existants (`CharpyContactsNative`, `TileFrameNative`) : `CrowdPlan` reste la
  référence GDScript, un jumeau `CrowdPlanNative` calcule un lot entier d'un coup, et un test vérifie qu'ils
  donnent les mêmes positions. À écrire **après** la mesure du prototype, pour ne pas optimiser avant de savoir.
- Reste : 2 (branchement), 3, 4 (adminpanel, à commiter par l'utilisateur), 5 (scène, mesure), 6, 7, 8.

Un ADR par phase ; celui du contrat s'écrit avec la branche 0. Migrations : la dernière est `0018_crate_load_kg.sql`, donc `0019` (population) et `0020` (notables) ;
revérifier avant d'écrire, d'autres PR peuvent en ajouter.

### 10.8 Non vérifié

- Aucun coût mesuré : ni foule, ni PNJ simultanés.
- Le dernier export du jeu compte **73** villages miniers, la copie du service NPC 71 (§3) : écart à éclaircir.
- Les droits exacts de `svc-universesimulator` sur les portefeuilles `npc`, à contrôler au lot 6.

### 10.9 Collisions de la foule

**Exigence de l'utilisateur (2026-12-11) :** un figurant ne **disparaît jamais sous les yeux** d'un joueur et n'est
**jamais traversable**. La v1 de cette section (figurant qui s'écarte localement ou s'efface) est abandonnée.

**Constat :** tout déplacement est décidé par le serveur, sans prédiction côté client. Sur le client, les autres
joueurs et les PNJ n'ont déjà aucune collision (`player.gd` : 37 corps de PNJ avaient fait passer le jeu de 37 à
8 images par seconde). Il faut donc que **le serveur connaisse chaque figurant proche d'un joueur**.

**Proposition (non validée) : un trajet déterministe, que le serveur rejoue.**

- `crowd_plan.gd` donne la position d'un figurant à partir de (village, n°, heure). Le client l'affiche ; le serveur
  calcule **exactement la même** et y place un corps de collision qui suit le trajet, **non répliqué** : aucun
  message réseau, Horizon non concerné.
- Le serveur ne fait ce calcul que pour les figurants **proches d'un joueur** (quelques dizaines de mètres).
- **Aucune réaction locale** : si le client faisait s'écarter un figurant, sa position ne correspondrait plus à celle
  du serveur. Le trajet reste le même pour tous.
- **Contact** : un figurant en marche **pousse doucement** le joueur qui se met en travers, comme dans une foule
  réelle ; un camion est **arrêté** comme par un obstacle. On ne l'écrase pas.
- **Parler à un figurant** : il devient un **objet réseau** le temps de l'échange (il s'arrête, se tourne), puis
  reprend son trajet. Seul cas qui coûte du réseau, et seulement pour lui. Demande un type d'objet léger (une
  définition JSON dans le jeu et dans Horizon, sans code Horizon) : **à valider**.
- **Apparitions et disparitions hors de la vue** : un figurant entre et sort par une porte, ou au-delà de la
  distance d'affichage. Un mort ou un départ n'est appliqué à la foule que **quand le figurant n'est pas visible**.
- Les PNJ incarnés doivent contourner ces corps : à traiter avec `NpcNavCache`.

**Points à prouver au lot 4 (prototype)** :
- l'écart entre la position vue par le client et la position serveur (horloge commune `Globals.reference_time()`),
  qui doit rester sous quelques centimètres ;
- le coût serveur de N corps qui bougent près des joueurs ;
- une rue dense où un joueur marche à contre-courant, et un camion qui traverse le village.
