# Réflexion : l'économie de la foule et le lore

- **Statut :** proposition. Le premier lot est écrit, sur la branche `feat/crowd-economy`, **éteint par défaut**.
- **Date :** 2026-12-27
- **À lire avant :** `2026-12-10-faune-train-population.md` et `2026-12-10-plan-implementation-population.md` (§6 bis,
  « une caisse par village »). Leurs décisions sont gardées.
- **Repères :** **[Fait]** = lu dans le code ou dans le fichier de monde. **[Lore]** = écrit dans la documentation
  narrative. **[Proposition]** = de moi, à valider.

## 1. En bref

- La foule travaille déjà à l'écran, mais elle ne gagne rien, n'achète rien et ne manque de rien.
- **[Proposition]** Chaque heure, un calcul par statut (jamais par personne) : ARES paie, le village se loge et achète,
  l'argent revient à ARES. Il ne reste au village qu'une petite caisse, qui se stabilise.
- L'ambulant est payé à la tâche. Si l'usine n'a plus de lingots, il n'y a plus de tâche, donc plus de paie. **C'est le
  lien avec les joueurs** : leurs livraisons font vivre les gens.
- Le calcul est stable. Mais les usines consomment beaucoup : sans joueurs, elles s'arrêtent au bout de 9 heures. Il faut
  donc décider d'un minimum fourni par ARES (question 1).

## 2. Ce qui existe

**[Fait]**

| Sujet | État |
|---|---|
| Biens suivis | deux : minerai d'or concassé et lingots d'or. Ni eau, ni nourriture |
| Consommation | une seule : les fonderies des usines, 4 kg/h pour 1 000 habitants, multipliés par `economyScale` (125), soit **500 kg/h** |
| Production | aucune par la foule. Le minerai et les lingots viennent des joueurs |
| Population | cohortes enfant, adulte, âgé, par village. `couple_economy` = 0 |
| `couple_economy` = 1 | les flux « pour mille » suivent la population vivante, mais **pas les seuils ni les cibles** |
| Caisse du village | un nombre (`village_funds.anonymous_share`), à 0. Aucun compte `economie` derrière |
| Statuts | réfugiés 5 %, ouvriers 3 %, contremaîtres 3 % de la production, le reste ambulant. Le jeu ajoute les postes de service (gardes 2 %, services 4 %, cadres 1,7 %) |
| Trésorerie d'ARES | elle émet 10 millions dès qu'elle passe sous 2 millions ou ne peut pas payer |
| Plafond d'émission | `mintCeiling` borne **une émission**, pas le total. Rien ne limite la masse monétaire dans la durée |
| Rations | le jeu a un distributeur de nutri-gris, gratuit, par trois. Je n'ai pas trouvé de faim ni d'effet quand on mange |

## 3. Ce que dit le lore

**[Lore]** Pages de `docs/narrativeDesign/` : « Fondations et modèle » (`ares_1_fondations_modele`), « Gouvernance et
maillage » (`ares_2_gouvernance_maillage`), pages des consommables. Fiches des PNJ : `npc/config/lore/tarsis_3/`.

| Thème | Ce qui est dit | Où |
|---|---|---|
| Ambulants | payés à la tâche, selon le volume produit. Plus de huit sur dix au village | gouvernance ; `travail.md` |
| Leur repas | le strict minimum chaque jour, fourni par ARES Living | gouvernance ; `nourriture.md` |
| Leur lit | couchette à tour de rôle, ou chambre à la nuit, au tarif d'ARES | gouvernance ; `village.md` |
| Leurs outils | loués à ARES, avec de mauvais intérêts | gouvernance ; `travail.md` |
| Réfugiés | payés à la tâche et en coupons, valables seulement chez ARES. Petit module, bail revu chaque mois | fondations, gouvernance ; `planete.md` |
| Ouvriers, gardes | salaire à l'heure. Droit d'acheter leur logement, à crédit | gouvernance ; `travail.md`, `village.md` |
| Cadres | mangent des produits importés. Les pénuries locales ne les touchent pas | gouvernance ; `nourriture.md` |
| Magasin | le Centre de l'abondance, d'ARES Living. On est mieux servi avec un bon livret | gouvernance ; `nourriture.md` |
| Convois | sécurité d'abord, puis rations, eau et médicaments, puis le minerai | gouvernance ; `ares.md` |
| Capo | peut réquisitionner les stocks du village | gouvernance |
| Mutations | un ambulant ne reste pas plus d'un mois | gouvernance ; `village.md` |
| Vieillesse | pas de retraite | `village.md` |

Trois remarques :
- La documentation ne donne **aucun prix ni aucun salaire**.
- Elle écrit encore « Tarsis IV » pour Sandbox. C'est Tarsis 3.
- Le lore parle surtout de dédurium. Le jeu ne suit que l'or. Je reste sur l'or.

`secrets.md` ne sert à rien ici, et rien de ce fichier ne doit finir dans une phrase de PNJ.

## 4. Le modèle proposé

**[Proposition]**

### Qui gagne quoi

| Statut | Paie | Suit le travail ? | Logement |
|---|---|---|---|
| Ambulant | à la tâche | oui | couchette, à la nuit, prise sur la paie du jour |
| Réfugié | à la tâche, une part en coupons | oui | bail au mois, coupons d'abord |
| Ouvrier, service, garde | à l'heure | non | crédit au mois |
| Contremaître | à l'heure, un peu plus | non | crédit au mois |
| Cadre | au jour | non | compris ; une part de sa paie quitte la planète (importations) |

Les enfants ne travaillent pas dans ce calcul. Les âgés travaillent, puisqu'il n'y a pas de retraite.

**L'activité** (0 à 1) dit quelle part du travail est possible. Pour une usine : a-t-elle assez de lingots pour l'heure
qui vient ? C'est le **stock réel** du village. Une mine ne consomme rien : son activité vaut 1 (question 2).

### Le tour de l'argent

```
ARES ──paies──▶ caisse du village ──logement, magasin──▶ ARES
                        └── importations des cadres ──▶ hors de la planète
```

- Les coupons ne sont **pas de l'argent**. Ils sont comptés à part et ne servent qu'à ARES.
- La ration du jour est donnée. Elle n'est pas vendue, donc pas comptée en crédits.
- Rien n'est créé : caisse + dépenses + importations - paies ne bouge pas (hors héritages, déjà comptés).

### À quoi sert la caisse

- Elle est le patrimoine des habitants, comme décidé le 10 décembre.
- Elle amortit : une usine à l'arrêt garde une petite caisse, une usine servie en a quatre fois plus.
- Plus tard, elle peut payer de petites demandes du village (lot 7).

### Ce que le village prend dans ses vrais stocks

- **Aujourd'hui :** les lingots de l'usine, par le flux qui existe. Je n'ajoute aucune consommation.
- **Quand la nourriture sera dans le jeu :** des rations. À 1 kg par personne et par jour (hypothèse), une mine en prend
  250 kg par jour, une usine 1 000 kg, la planète 65 tonnes, soit environ 50 camions pleins par jour.
- Les cadres n'y touchent pas : ils mangent importé.

### Ce que le joueur ressent

| Il voit | Quand | Lot |
|---|---|---|
| Des gens qui se plaignent de la paie, ou qui soufflent | l'activité baisse ou remonte | 2 |
| Des missions de rations, urgentes avant le minerai | la nourriture existe | 3 |
| Des prix qui montent | déjà vrai pour l'or : le stock est bas | existe |
| Un village plus ou moins à l'aise | caisse et gêne | 2 |

Ce qu'un PNJ peut dire, selon son statut et la valeur vraie du moment :
- ambulant, usine à l'arrêt : « Pas de lingots, pas de tâche. Pas de tâche, pas de paie. »
- réfugié : « La moitié en coupons. Ça ne sert qu'au magasin. »
- ouvrier : « Moi je suis à l'heure. Mais si ça dure, ils vont en muter. »
- contremaître : « Le quota ne baisse pas parce que le dépôt est vide. »

## 5. Réglages

**[Fait, sur la branche]** Défaut, puis type de village, puis village. L'interrupteur est à 0 et **tous les montants sont
à 0**. Les valeurs proposées ne sont que des essais : aucune n'est dans le lore.

| Réglage | Défaut | Essai |
|---|---:|---:|
| `crowd_economy` | 0 | 1 |
| `pay_itinerant_day` | 0 | 60 |
| `pay_refugee_day` | 0 | 60 |
| `pay_refugee_coupon_share` | 0 | 0,5 |
| `pay_worker_hour` | 0 | 12 |
| `pay_foreman_hour` | 0 | 18 |
| `pay_executive_day` | 0 | 900 |
| `executive_import_share` | 0 | 0,6 |
| `lodging_itinerant_night` | 0 | 15 |
| `lodging_refugee_month` | 0 | 600 |
| `lodging_resident_month` | 0 | 1 200 |
| `crowd_spend_share_day` | 0 | 0,25 |
| `crowd_activity_floor` | 0 | à décider, voir §6 |
| `crowd_fund_days` | 30 | 30 |
| `work_hours_per_day` | 10 | 10 |
| `crowd_elder_work_share` | 1 | 1 |
| `service_guard_share` | 0,02 | 0,02 |
| `service_worker_share` | 0,04 | usine : 0,03 |
| `service_executive_share` | 0,017 | usine : 0,009 |

- Les trois parts de service recopient celles du jeu (`CrowdStatus.POSTS`). Si l'un change, l'autre doit suivre.
- L'usine a moins de postes connus du jeu : pas de `bar`, de `retail_shop` ni de `mine_administration` dans sa scène.

Repère pour juger les montants : une mission solo de minage paie environ **2 200 crédits** au prix de base (608 kg x 6 x
0,6). Un ambulant à 60 par jour mettrait plus d'un mois à les gagner.

## 6. Est-ce que ça tient ?

Simulation d'un mois de 30 jours, heure par heure, avec la vraie démographie du moteur et les valeurs d'essai. La caisse
part de 0. Tout est en crédits. À refaire avec
`cargo test a_month_of_the_planet -- --nocapture`.

| Lieu | Paies | Retour à ARES | Importations | Caisse, jour 15 | Caisse, jour 30 |
|---|---:|---:|---:|---:|---:|
| Mine, 250 habitants | 470 301 | 382 342 | 53 005 | 37 728 | 34 954 |
| Usine, 1 000 habitants, servie | 1 676 077 | 1 431 605 | 109 710 | 134 221 | 134 762 |
| Usine servie à moitié | 1 092 724 | 915 106 | 109 710 | 67 634 | 67 908 |
| Usine sans livraison (9 h de stock) | 524 905 | 380 707 | 109 710 | 34 517 | 34 488 |
| Planète, usines servies | 113 196 603 | 95 213 510 | 8 975 208 | 9 013 580 | 9 007 885 |
| Planète, usines arrêtées | 57 454 387 | 44 268 296 | 8 975 208 | 4 211 557 | 4 210 883 |

La planète = 71 mines et 47 usines, soit 64 750 habitants au départ.

**Ce que ça dit :**
- **Stable.** La caisse se remplit en deux semaines, puis ne bouge plus. Au bout de 180 jours, la planète tient 9,9
  millions, pour 71 912 habitants : la caisse par personne reste la même.
- **La masse monétaire ne s'emballe pas.** Avec de vrais comptes, la foule garderait environ 9 millions **une seule
  fois**, soit moins qu'une émission d'ARES (10 millions).
- **Les importations coûtent.** Environ 9 millions par mois quittent la planète. ARES doit les réémettre, ou les gagner
  en exportant (question 4).
- **Une usine arrêtée fait mal aux bonnes personnes.** Les ambulants ne peuvent plus payer leur couchette. Les ouvriers et
  les cadres ne sentent rien. C'est le lore.

**Le vrai problème est ailleurs. [Fait]** Une usine de 1 000 habitants consomme 360 tonnes de lingots par mois, soit 4,3
millions de crédits au prix de base. Toutes les usines : 23,5 tonnes par heure, donc **742 missions solo par jour**
(760 kg chacune). Avec peu de joueurs, presque toutes les usines seraient à l'arrêt tout le temps. La gêne serait partout,
donc elle ne voudrait plus rien dire.

**[Proposition]** Un minimum fourni par ARES : `crowd_activity_floor`. À 0,4, l'ambulant d'une usine vide gagne 24 par jour
et paie son lit (15). Une livraison fait donc une vraie différence, sans misère générale. Ce minimum ne joue que sur la
paie : il n'ajoute aucun lingot au stock.

**Limites de ce calcul :**
- une seule caisse par village : l'épargne des ouvriers et des ambulants s'y mélange ;
- les mutations mensuelles ne sont pas simulées ; elles s'annulent si les villages échangent autant de monde ;
- les convois de réfugiés (écrits le même jour, à part) ne changent pas encore les paies : le calcul lit la part de base
  des réfugiés ;
- un an de démographie passe en un jour, donc un mois de paies couvre 30 ans de vie.

## 7. Garde-fous

- **Aucun joueur ne touche à cet argent.** La caisse n'achète et ne vend rien aux joueurs dans le lot 1.
- La caisse ne passe jamais sous 0. Elle ne monte pas au-dessus de 30 jours de paie (`crowd_fund_days`).
- Des réglages absurdes (négatifs, énormes) ne créent pas d'argent : testé sur 2 000 tirages.
- Après un arrêt du service, au plus 24 pas sont rejoués, comme pour la population.
- Aucun portefeuille par citoyen. Un village = une ligne en base, écrite une fois par heure, en une seule requête.
- Rien n'est demandé au serveur de jeu ni à Horizon.
- Avec de vrais comptes : un seul virement par village et par jour, du **solde net**, avec sa clé. Et un plafond du total
  émis par ARES, qui n'existe pas aujourd'hui.
- Si un jour la caisse paie des missions : un budget par jour, jamais plus qu'une part de la caisse, sinon livrer puis
  reprendre devient rentable.

## 8. Les lots, dans l'ordre

| Lot | Contenu | Utile seul parce que |
|---|---|---|
| **1 (écrit)** | le calcul, en observation, éteint. Lecture : `GET /api/admin/population/economy` | on règle les montants en regardant des courbes |
| 2 | activité et gêne dans les faits du village ; les PNJ en parlent selon leur statut | visible en jeu, sans argent réel |
| 3 | les rations comme vraie ressource, quand leurs caisses existent dans le jeu ; un apport de base par les convois d'ARES ; seuils qui suivent la population | nouvelles missions, vraies pénuries |
| 4 | relier la paie aux événements du village (`988f70e` : mutations, convois de réfugiés, visite du capo) | un convoi pèse sur les coupons et les logements |
| 5 | vrais comptes `economie`, virement net par jour, plafond d'émission | l'argent de la foule devient réel |
| 6 | les recettes vont aux filiales (Living, Infra, Pharma...), qui deviennent de vraies corporations | les filiales ont une vie économique |
| 7 | le village paie de petites demandes avec sa caisse, sous budget ; réquisition du capo | la caisse sert au jeu |

Le lot 5 doit attendre le lot 3 : c'est la règle déjà posée (« salaires réels à zéro tant que la nourriture n'est pas
là »).

### Autres pouvoirs qu'ARES

Le moteur ne connaît que des statuts, des paies, un logement et un magasin. Rien n'y dit « ARES ». Un autre pouvoir met ses
propres valeurs, par type de village ou par village. Il manque un étage « par pouvoir » dans les réglages : à ajouter quand
le deuxième pouvoir arrivera.

## 9. Décisions (27 décembre 2026)

**Principe :** une économie poussée et réaliste, sans argent magique. Chaque crédit a un payeur et un receveur. Seule ARES
en crée, par une émission enregistrée : les fondations sont de grands pays.

1. **Usines sans joueurs :** ARES garantit 40 % du travail. Les marchandises qui manquent viennent par convoi : elles sont
   comptées, au prix de base, et payées hors de la planète (`convoys`). *Fait.*
2. **Minerai :** la foule n'en extrait pas ; les joueurs seuls remplissent les dépôts. *Fait (rien à changer).*
3. **Montants :** ceux du §5 ; une mission en solo (environ 2 200 crédits) paie plus qu'un mois d'ambulant. Ils sont dans le
   fichier de monde d'ARES (`federation.population`). *Fait.*
4. **Importations des cadres :** l'argent quitte la planète, et c'est compté. *Fait.*
5. **Rations :** une marchandise à transporter, plus tard ; au début les convois d'ARES apportent tout. *À faire (lot 3).*
6. **Dettes :** les PNJ en parlent, on ne les compte pas. *Fait.*
7. **Coupons :** pas pour les joueurs aujourd'hui, la porte reste ouverte.
8. **Postes de village :** le Second et le Greffier sont des habitants, qui deviennent PNJ quand on leur parle. *Fait.*
9. **ARES est fermée aux joueurs** pour le moment : ses postes et ses entreprises vont à la foule et aux PNJ. *Fait.*
10. **Régions :** aucune sur Tarsis ; le moteur reste ouvert.

**Ce qui reste en observation :** l'argent de la foule est compté, mais aucun compte d'`economie` ne bouge. Les vrais
comptes (lot 5) attendent les rations (lot 3), comme décidé le 10 décembre.
