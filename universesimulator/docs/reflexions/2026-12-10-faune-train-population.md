# Réflexion : faune, train, villes denses — un moteur de population

> **Suite : plan d'implémentation** → `2026-12-10-plan-implementation-population.md` (même dossier).
> Le plan **v2 a été vérifié dans le code et corrige** plusieurs constats ci-dessous (flux « par habitant »,
> nourriture absente de l'économie, rôle de la gateway NPC, réactifs côté serveur) : en cas de
> différence, **le plan fait foi**.

- **Statut :** exercice de réflexion, **rien décidé, rien implémenté** (ce n'est pas un ADR).
- **Date :** 2026-12-10
- **Objectif :** faune, train et villes très peuplées, **performants**, sans épuiser le réseau et
  **sans surcharger Horizon**.

## Constats sur l'existant

- `resourcesDynamic` n'est **pas** un service de ressources : c'est un service d'**éphémérides**
  (trajectoires de planètes/lunes échantillonnées, messages `init` / `transform` avec
  `from_timestamp`, `duration_s`, `frequency`). Modèle « on envoie une trajectoire une fois, le
  client interpole » : exactement ce qu'il faut pour le train.
- `universesimulator` est un **orchestrateur lent** (tick 300 s, REST + PostgreSQL, un seul écrivain
  par verrou consultatif, ADR 0003/0010). Il a le graphe de routes, les villages, les flux, les prix.
  Aucune notion de position ; il ne doit pas être dans le chemin temps réel.
- Horizon = routage + server meshing (zones AABB possédées par des serveurs Godot, `parent_id` pour
  les objets mobiles type véhicule). Tout ce qui passe par Horizon à chaque tick coûte cher.

## Principe directeur : trois couches

Un objet ne coûte du réseau/CPU que s'il est **proche d'un joueur**.

| Couche | Contenu | Où | Fréquence |
|---|---|---|---|
| 1. Macro | densités de faune, horaires/capacités des lignes, demande, démographie | universesimulator (ou moteur frère) | minutes |
| 2. Analytique | position du train = f(temps) ; graine de peuplement | formules déterministes + horloge planétaire partagée | à la demande |
| 3. Matérialisée | entités réelles (physique, IA) | serveur de zone Godot | temps réel, près des joueurs seulement |

## Train — HORS PÉRIMÈTRE de cette réflexion (décidé le 2026-12-10)

> L'utilisateur sort le train de l'échange : il ne sera **pas géré par le même système** que la
> faune et la population (moteur de population). Section conservée pour mémoire uniquement ; les
> questions « train pilotable » et « frontières de zones » sont abandonnées ici.

- Un train = **horaire sur un graphe** : `(ligne, t_départ, profil de vitesse)` ; position = fonction
  pure du temps sur un spline de voie (rails cuits : `grade_profiles.pack`).
- **Fret = économie pure** : une jambe de transport (ADR 0006) confiée à un train automatique = ETA +
  stock qui bouge à l'arrivée, **zéro entité, zéro message jeu**.
- **Matérialisation** seulement si un joueur est proche d'une gare/segment : un convoi cinématique à
  la position calculée ; un message aux clients « train X, spline S, t0, profil », extrapolation locale ;
  un seul transform par train (wagons dérivés le long du spline).
- Joueurs à bord : le train est un **parent** (comme un véhicule), position locale des joueurs.
- Perturbations (panne ADR 0020, voie bloquée) : état `override` qui prime sur l'horaire, puis retour
  à l'analytique. Événements rares.
- **Point dur** : franchissement de frontière de zones avec passagers. La formule déterministe permet
  d'instancier au bon endroit sans protocole de transfert, mais le cas reste à étudier.

## Faune et population (écosystème)

**Données** : cohortes (espèce × cellule de biome × classe d'âge) = un effectif. Pas d'animaux stockés.

**Dynamique** : naissances (adultes fertiles, nourriture, densité ; Poisson), morts (âge, faim,
prédation, chasse), migrations entre cellules, capacité d'accueil par biome. **Hybride** :
déterministe au-dessus d'un seuil, **stochastique en dessous** + **effet Allee** (population minimale
viable) → l'extinction est réelle.

**Statut « en voie de disparition »** : *dérivé* (effectif + tendance, façon UICN), jamais stocké.
Alimente : missions (protection, recensement, repeuplement), prix des produits rares, quotas/réserves
(hiérarchie politique de `social`).

**Évaluation paresseuse** : stocker `(état, dernier_t)` et faire avancer une cellule **à la demande**
(pas grossiers sur le temps écoulé) quand un joueur approche ; tick de fond seulement pour les
agrégats régionaux (statut des espèces). Millions de cellules sans coût proportionnel.

**Deux faunes** : *ambiance* (cosmétique, générée côté client depuis une graine `cellule+époque`,
coût serveur nul) et *gameplay* (chassable/dangereuse, paliers ci-dessous).

### Intelligence = attribut à budget plafonné

| Palier | Nature | Coût |
|---|---|---|
| Anonyme | effectif dans une cohorte, tiré par graine déterministe à la matérialisation | quasi nul |
| Réactif | machine à états (fuir, chasser, brouter), sans mémoire ni identité | faible |
| Notable | identité persistante, traits hérités, historique, relations | moyen |
| Pensant | persona, mémoire, dialogue (studio NPC) | élevé |

- Taux de chaque palier par espèce ; trait éventuellement **héritable** (mutation rare) → émergent.
- **Quotas** d'esprits « pensants » par zone et global (rôle de garde-fou de la gateway NPC).
- **Promotion** : interaction d'un joueur avec un anonyme → il reçoit un id ; la graine garantit la
  cohérence avec ce que le joueur a vu. **Rétrogradation** sans interaction après un délai : retour à
  la cohorte, on ne garde que ce qui compte (relation avec ce joueur).
- **Conservation / emprunt-restitution** : matérialiser = retirer de la cohorte ; despawn = restituer
  (bail à durée limitée si crash). Pas de duplication, pas de farm de spawn : une zone vidée reste vide.
- Retour vers la simulation **agrégé** (« 3 tués dans la cellule X » en lot), jamais animal par animal.
- Spawn/despawn avec **hystérésis**, plafond d'entités par zone, budget CPU d'IA par serveur de zone
  (IA 2-5 Hz, animation côté client).

## Villes très denses sans un PNJ intelligent par habitant

Même moteur : cohortes par quartier × métier × classe d'âge.

- **Horaires analytiques** : à l'heure h, fraction au travail / marché / taverne / chez soi → densité
  ambiante par lieu, sans simuler personne.
- **Identité par emplacement** : le citoyen k du quartier Q = `hash(Q, k)` → mêmes visage/nom/métier
  à chaque fois, **sans rien stocker**.
- **Échelle d'interaction** : fond (foule cosmétique client, sans réseau) → réactif (règles simples :
  s'écarte, crie, fuit, appelle la garde ; serveur de zone) → conversationnel (promu : persona,
  mémoire ; studio NPC) → clé (PNJ permanent écrit à la main).
- **Réaction collective par événements** : un tir/vol = **un** événement `{type, position, intensité,
  acteur}` traité à l'échelle de la région ; agents visibles réagissent localement ; le reste =
  scalaires par quartier (peur, tension, réputation) qui décroissent. Aucun message par habitant.
- **Couplage économie** : aujourd'hui les flux des villages sont des taux fixes (`ratePerHour`) ;
  avec des cohortes, la consommation vient de la population réelle (famine → morts → moins de
  consommation) ; la tension d'un quartier peut fermer des commerces / faire monter les prix.

## Où mettre quoi (non tranché)

- A : tout dans universesimulator → trop lent, REST, rôle d'orchestrateur : déconseillé.
- B : généraliser le modèle `resourcesDynamic` en « trajectoires analytiques » (trains).
- C : tout dans le serveur de zone Godot → rapide mais état perdu au redémarrage, incohérent entre serveurs.
- **Penchant** : universesimulator (ou moteur frère) possède les **politiques et la démographie
  macro** ; un module analytique à la `resourcesDynamic` publie trajectoires et graines ; le serveur
  de zone ne fait que la **matérialisation**. Ne pas fusionner universesimulator et resourcesDynamic
  (cadence et nature différentes). Le **moteur de population** (cohortes, graine d'identité,
  emprunt/restitution, promotion/rétrogradation, quota) doit rester une **bibliothèque générique**
  réutilisable par faune et villes. Module de universesimulator vs service frère : à trancher.
- Cohérent avec le principe gateway NPC : portail de sécurité (quotas, débits, bornes), la logique de
  comportement reste côté client / studio.

## Garde-fous Horizon

- Horizon ne voit que des **événements**, jamais des ticks (train : 1 message départ, 1 arrivée,
  1 par matérialisation ; faune : 0 en régime établi).
- Spawns **par lot** au chargement d'un chunk.
- Jamais de réplication continue de positions pour du non-interactif : état + temps, extrapolation client.
- Mesurer avant de généraliser : compteur « entités matérialisées par serveur de zone » + seuil de refus.

## Risques

- Extinction par griefing → réserves, saisons, plancher de repousse.
- Instabilité proie-prédateur → calibrage, plafonds, amortissement.
- Cellule de frontière entre deux zones → un seul propriétaire pour les emprunts.
- Coût client de la foule = vrai plafond d'une ville dense (rendu/navigation, pas réseau).
- Trop de notables persistés → on retombe sur un PNJ par habitant : règle de rétrogradation stricte.

## Questions ouvertes

1. ~~Train pilotable ?~~ — hors périmètre (le train ne relève pas de ce système).
2. ~~Faune ambiance ou gameplay ?~~ — **tranché : chasse ET danger** (voir ci-dessous).
3. ~~Persistance au redémarrage ?~~ — **tranché : doit survivre** (voir ci-dessous).
4. ~~Trains aux frontières de zones~~ — hors périmètre.

## Orientations validées par l'utilisateur (2026-12-10)

Réponses aux questions d'affinage de la 2e passe (ce sont des **orientations**, pas encore un ADR) :

- **Intelligence héritable : oui, voulu.** Si l'émergence part dans des directions imprévues, c'est
  considéré comme une bonne source d'expériences. Conséquences à anticiper : il faut une **généalogie**
  (parents → enfants) et des traits transmis avec mutation rare ; les **quotas d'esprits pensants**
  restent le garde-fou de coût (l'émergence ne doit pas faire exploser le budget) ; prévoir de
  l'**observabilité** sur la dérive (distribution des traits par espèce) sans alertes bruyantes.
- **Mort d'un notable : la trace dépend de la famille.** S'il a eu une famille / des enfants → il laisse
  une trace (descendance, héritage, relations qui survivent, deuil). Sans famille → disparition simple
  (retour au compte de la cohorte). La règle de rétrogradation reste stricte : seuls les liens qui
  comptent sont conservés.
- **Démographie des villes dynamique : oui** (naissances, morts, migrations). Couplée à l'économie
  (consommation issue de la population réelle, famine → morts, tension de quartier).
- **Niveau « fond » cosmétique côté client : oui**, y compris pour la ville très dense. Les figurants
  lointains / de fond ne sont pas interactifs avant promotion ; aucun coût réseau.

## Orientations validées, 2e passe (2026-12-10)

- **Héritage = surtout économique**, plus éventuellement le **caractère** et le **visuel**.
  **On n'hérite pas des amis / relations** (liens sociaux, rancunes, liens avec des joueurs ne se
  transmettent pas). Le modèle de données d'un héritier reste donc petit : parents, biens/patrimoine,
  traits de caractère, apparence. Pas de graphe relationnel à transmettre.
- **Première itération : ne pas borner la dérive émergente.** On contrôlera par **expériences** ce
  qu'il faut limiter. Conséquence : ne pas coder de plafonds de dérive a priori.
- **La performance est la seule limite à contrôler** : budgets de coût (entités matérialisées par
  serveur de zone, esprits pensants, CPU d'IA, taille de la généalogie persistée). Les quotas
  d'esprits pensants deviennent des **budgets de performance**, pas des bornes de comportement.
  Corollaire : il faut d'abord de la **mesure** (compteurs, histogramme des traits par espèce,
  coût par palier) pour pouvoir expérimenter ; cohérent avec « jamais coûter de perf au jeu ».

## Succession (déshérence validée le 2026-12-10, partage encore ouvert)

- **Validé par l'utilisateur** : sans héritier, l'argent **retourne à la commune** et les biens
  physiques restent **lootables** sur place.
- **Sans héritier** : le patrimoine **retourne à la commune**. Raisons : conservation de
  la valeur (trésoreries et politique d'émission, ADR 0009 : un patrimoine qui s'évapore = déflation
  sauvage), cohérence avec la hiérarchie politique de `social` (la déshérence remonte comme les
  autres flux), levier de gameplay (une commune à nombreux décès sans héritier s'enrichit).
  Alternatives écartées pour l'instant : perte pure (plus simple), ou tout lootable.
- **Nuance** : l'**argent** va à la commune ; les **biens physiques** (outils, objets) restent sur
  place, **lootables**, comme une trace dans le monde.
- **Faune** : pas de patrimoine, la question ne concerne que citoyens et notables économiques.
- **Validé (2026-12-10) — avec héritiers : partage égal.** Testament (héritier désigné, part plus
  grande) = extension ultérieure possible, pas pour la 1re itération. Écarté pour l'instant :
  héritier unique.
- **Validé (2026-12-10) — héritier mort avant son parent : sa part est redistribuée aux autres
  héritiers** (option la plus simple ; pas de remontée de la généalogie). Écarté pour l'instant : la
  part va aux enfants de l'héritier prédécédé. Si aucun héritier vivant ne reste → déshérence
  (commune).

## Faune : décisions du 2026-12-10

- **Chasse et danger : oui.** La faune de gameplay existe (pas seulement l'ambiance) → les paliers
  **réactif** (fuir/chasser) et **notable** sont nécessaires pour la faune, en plus de l'anonyme.
  La faune d'ambiance purement cosmétique (client, graine) reste en complément.
- **Persistance : la faune doit survivre aux redémarrages.** Cohortes (effectifs) et notables
  (identité, lignée, patrimoine) persistés ; les anonymes matérialisés se retrouvent par graine +
  effectif de cohorte ; les baux d'emprunt expirent au redémarrage et restituent les animaux à la
  cohorte (l'état éphémère d'un anonyme non promu, ex. blessure, peut être perdu).

- **Danger : la faune menace les joueurs, les citoyens ET d'autres animaux (validé 2026-12-10).**
  Couplage faune ↔ démographie des villes : une surpopulation de prédateurs fait des morts parmi les
  citoyens (cohortes de quartier) et dans la faune (prédation). Conséquences de conception : protection
  des villages = gameplay (gardes, chasseurs payés par la commune, missions de battue) ; la mortalité
  par prédation s'ajoute aux morts naturelles dans les deux moteurs ; la proximité ville/biome devient
  un paramètre de risque (pression des prédateurs sur les cellules voisines d'un village).

## Contexte de déploiement : la première planète (noté le 2026-12-10)

- **La première planète, `tarsis_3` (SandBox, gouvernée par ARES), est un désert sans animaux.**
  Conséquence : la **faune n'a pas de terrain d'essai** sur la première planète. La première
  itération du moteur de population portera donc sur les **citoyens** (démographie dynamique,
  notables, généalogie, succession) ; la faune (cohortes, prédation, chasse, danger) viendra avec une
  planète à biomes vivants. Le couplage prédateurs ↔ villages n'est pas à traiter en 1re itération.
- Le moteur reste **générique** (même abstraction pour citoyens et faune) pour que la faune s'y branche
  plus tard sans refonte.

- **Statistique ET visuel (validé 2026-12-10)** : la menace (prédateurs → villages) tourne **toujours**
  en statistique au tick macro, et devient **visuelle/matérialisée quand un joueur est présent** ;
  les deux coexistent (même principe que les trois couches). **Joueur qui arrive en pleine attaque (validé 2026-12-10) :**
  le résultat statistique déjà calculé **s'impose** — la scène démarre « en cours » dans un état
  cohérent (morts déjà comptées), elle n'est pas rejouée depuis le début ; le joueur peut influer sur
  la **fin** de l'attaque (défense → pertes évitées), renvoyée à la démographie comme événement agrégé.
- **Absence de faune sur `tarsis_3` = décision de lore** (pas une limite technique). Les populations
  de départ (citoyens, éventuellement faune ailleurs) seront **estimées**, puis discutées avec le
  **lore et les game designers**. On conçoit **générique**, mais en ne bâtissant que ce qui est
  possible/utile maintenant.

## Démographie des citoyens : décisions du 2026-12-10

- **Naissances** : dépendent de la **nourriture disponible** (stocks du village dans universesimulator)
  et d'une **probabilité d'enfanter liée à la prospérité du village**.
- **Morts** : naturelles (vieillesse, maladie, famine) **et accidents du travail** (mines, etc.) ;
  la prédation s'y ajoutera avec la faune (plus tard).
- **Migrations** : oui, entre villages le long du **graphe de routes existant** → permet des
  **transferts de population**.
- **Granularité des cohortes** : un **village = une seule unité**. Les **quartiers** n'existent que dans
  les **grandes villes**, définis par des **POI** (validé le 2026-12-10). 1re itération : villages seulement.
- **Une seule économie, une caisse réelle par village** (validé le 2026-12-10) : le patrimoine est une part
  de cette caisse ; seul un notable incarné a son propre compte (détail : plan, §6 bis).
  **Un parent notable suffit à 100 %** pour la 1re expérience. **La nourriture arrive
  prochainement** dans le jeu.
- **Présence mixte des notables** (validé le 2026-12-10) : personnages fixes par village + notables qui se
  relaient. **Un poste (maire…) ne s'hérite pas** : le village choisit un nouveau titulaire.
- **Politique réservée aux PNJ au départ** (validé le 2026-12-10), ouverte aux joueurs plus tard.
- **Choix d'un titulaire** (validé le 2026-12-10) : délai de vacance, puis tirage pondéré (caractère,
  ancienneté, patrimoine), réglable.
- **Foule : jamais de figurant qui disparaît sous les yeux d'un joueur, jamais traversable** (exigence du
  2026-12-11). Remplace l'idée « réactions locales côté client / s'efface » ; voir plan §10.9.
- **Tout est réglable** (validé le 2026-12-10) : chaque paramètre est configurable ; les vraies valeurs
  ne sont pas nécessaires au début.
- **Vitesse démographique (validé 2026-12-10)** : horloge démographique **distincte de
  `SIM_TIME_SCALE`** (flux économiques), **réglable et configurable** ; **stades de vie** (enfant,
  adulte, âgé) à durées réglables séparément ; délai de gestation pour les naissances ; environnement
  d'expérience **accéléré** (dev) pour observer l'émergence sur plusieurs générations.
- **Le temps passe serveur éteint : oui** (validé), avec **rattrapage plafonné** par pas grossiers
  (jamais un monde vieilli de plusieurs générations après un arrêt).

## Questions toujours ouvertes (à étudier ensuite)

- **Vitesse démographique** : durée réelle d'une vie / d'une génération = **question à poser aux game
  designers** (préparer les options et leurs effets). Valeur d'essai envisagée : 1 an de jeu = 1 jour
  réel (vie ≈ 80 jours, génération ≈ 3-4 semaines).

- **Généalogie (décidé le 2026-12-10)** : pour les **notables**, la lignée est tracée **au-delà de
  parents/enfants** (ancêtres conservés sur plusieurs générations) ; seuls les notables ont une
  généalogie, les anonymes n'en ont pas → le coût de stockage suit le nombre de notables, donc reste
  gouverné par le budget de performance. Profondeur exacte : non fixée (à régler par expérience).
- **Devenir notable (validé le 2026-12-10)** : **héritage des parents** — un enfant est notable
  d'office si **au moins un** de ses deux parents l'est (un seul suffit). Les autres pistes
  (promotion à l'interaction d'un joueur, tirage selon traits) restent possibles en complément pour
  les enfants de parents non notables.
- **Rétrogradation des notables : laissée de côté pour la 1re itération (décidé le 2026-12-10).**
  Le statut de notable se diffuse par héritage (un parent suffit) et n'est pas retiré ; on **observe
  la croissance** de la population de notables et on ne posera une règle (ex. sans interaction joueur
  ni descendance notable depuis longtemps, la lignée restant conservée) que si la performance l'exige.
  Cela remplace, pour la 1re itération, la « règle de rétrogradation stricte » évoquée plus haut.
- **Généalogie (reste)** : combien de générations garder en mémoire ; comment un enfant anonyme
  devient notable.
- Questions 1 à 4 ci-dessus (train pilotable, faune ambiance vs gameplay, persistance au redémarrage,
  frontières de zones).

## Statuts, mutations et événements liés au lore (2026-12-27)

- **Fait** : la composition sociale d'un village (réfugiés, ouvriers, contremaîtres ; le reste est ambulant) est réglée
  ici, `status_*_share`, par village ou type de village, et part dans les faits du village (`statuses`). Le jeu en tire
  le statut de chaque citoyen. Les métiers des bâtiments de service sont des parts fixes côté jeu (`CrowdStatus.POSTS`),
  car serveur et clients doivent tirer les mêmes sans rien se dire.
- **Décidé (utilisateur)** : les ambulants sont mutés au bout d'un mois au plus, **sauf ceux qui comptent pour les
  joueurs**. Pas encore écrit.
- **Proposé, à écrire ici plutôt que sur le serveur de jeu** : convois de réfugiés (la part monte, puis se résorbe),
  visite du capo, couvre-feu ; le jeu ne ferait que les montrer.
- **Fait (politique)** : le moteur de `social` reste ouvert, chaque pouvoir donne ses titres dans son fichier de monde
  (`federation.offices`, par niveau). ARES : directeur de site, second, géomètre, technologiste, logisticien, greffier ;
  secrétaire général, doyens, directeurissimes, généralissimes, maréchaux. Un niveau non décrit garde les titres
  habituels, et des postes modifiés à la main ne sont jamais repris. Le PNJ à la tête du village porte ce titre.
- **À décider (politique)** : les dix filiales d'ARES en corporations (`social` exige un dirigeant : un PNJ ou un poste
  vacant à permettre) ; les adjoints du directeur en vrais postes tenus par des notables ; les régions des maréchaux.
- **Demandé (utilisateur)** : des citoyens en décor **dans les mines d'ARES**. Aujourd'hui, ceux qui y travaillent
  disparaissent à l'entrée. Piste : les montrer au fond (stations et galeries déjà creusées, `MineLayout`), dessinés
  par le seul client qui y est, tirés de la graine du village et de celle de la mine : rien pour le serveur de jeu ni
  le réseau. Ils sont de poste aux heures de travail, jamais devant un front de taille qu'un joueur exploite.
