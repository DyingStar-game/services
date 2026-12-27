# Studio de PNJ : l'ouvrir aux équipes de narration

Analyse du 27 décembre 2026, sur la branche `feat/npc-llm-lore`. Aucun code n'a été changé.

- **Constaté** : lu dans le code, avec `fichier:ligne` (chemins depuis `services/npc/`). Rien n'a été lancé : ni studio, ni
  modèle, ni jeu.
- **Supposé** : signalé par le mot « supposé ».

## 1. En bref

Le studio est déjà un bon outil pour **un auteur seul qui fabrique un PNJ** : assistant de création, dialogues en cartes et
flèches, essais sans lancer le jeu, traductions relues, versions. Quatre choses empêchent une équipe de narration de se
l'approprier :

1. **Enregistrer, c'est publier.** Il n'y a ni brouillon, ni relecture, ni auteur dans l'historique, et le dernier qui
   enregistre écrase l'autre sans le savoir.
2. **Les notables et les citoyens ne s'écrivent pas.** Leur personnalité est du texte dans le code Rust.
3. **Le lore est invisible.** Le studio ne montre pas les pages de lore et ne permet pas de dire ce qu'un personnage sait.
4. **L'essai de conversation n'est pas fidèle au jeu** : ni le lore, ni les dialogues écrits, ni la façon de parler n'y sont.

## 2. État des lieux

| Sujet | Ce qui existe | Où |
|---|---|---|
| Création | Assistant en 3 étapes : nom vérifié auprès du jeu, modèle de départ, caractère | `studio/src/character/NewCharacter.tsx:111-113` |
| Fiche | 6 onglets : qui, journée, comportement, dialogues, parler, en direct | `studio/src/character/Editor.tsx:356-363` |
| Mode simple | Cache besoins, tâches, règles et savoir-faire | `studio/src/character/Editor.tsx:33`, `:378` |
| Dialogues | Texte exact ou consigne au modèle, réponses, gestes, répliques d'accueil et d'attente, annuler/rétablir | `studio/src/dialogue/Editor.tsx:443-729` |
| Contrôles | Réplique vide, réponse sans suite, réplique que rien n'atteint | `studio/src/dialogue/model.ts:102-133` |
| Essais | Dialogue joué ligne à ligne, conversation avec le modèle, banc de cas | `dialogue/Editor.tsx:731`, `character/Talk.tsx`, `character/Bench.tsx` |
| Retour du terrain | Phrases de joueurs restées sans réponse, à transformer en mots-clés | `studio/src/character/Unheard.tsx` |
| Traductions | Brouillon du modèle, relecture face à la source, jouées une fois « relues » | `studio/src/dialogue/Translate.tsx` |
| Versions | 50 par élément, comparer, rétablir, note facultative | `src/client/store.rs:539`, `studio/src/ui/History.tsx` |
| Accès | Compte du jeu (Keycloak) sur le studio du cluster | `src/client/api.rs:556-578` |

À corriger dans nos notes : la traduction « à froid » n'est plus « pas commencée ». Elle est faite et jouée selon la langue
du joueur (`docs/NPC_DIALOGUES.md` §7, `src/dialogue/mod.rs:641-644`).

## 3. Cinq parcours de narrateur

### 3.1 Créer un généraliste parleur

**Ce qui marche.** Nom proposé ou tapé, modèle de départ, quelques mots de caractère que le modèle de langage développe,
puis la fiche s'ouvre.

**Ce qui freine.**

- **Deux modèles de départ seulement**, un guide et une villageoise (`config/client/guide.yaml`, `villager.yaml`). Aucun
  ouvrier, ambulant, réfugié, garde ni cadre, alors que ce sont les statuts du lore.
- **Il part en jeu dès sa création** : l'assistant enregistre la fiche, ce qui réveille le client pour créer le PNJ
  (`NewCharacter.tsx:70`, `src/client/api/behaviours.rs:181-184`).
- **Il peut être muet sans modèle, sans que le studio le dise.** Une réplique en « consigne au modèle » sans texte de secours
  ne dit rien (`src/actions/dialogue_turn.rs:122-127`) ; une réponse décrite par son seul sens n'est pas reconnue
  (`dialogue_turn.rs:107-113`). Le contrôle du studio ne signale aucun des deux cas (`dialogue/model.ts:110-113`).
- **Les vrais généralistes sont hors du studio.** Les habitants de la foule tirent leur caractère, leurs pensées et leur
  métier de listes en Rust (`src/client/citizen.rs:143-175`, `:316-333`, `:347-354`), et leurs réponses sans modèle aussi
  (`src/npc/small_talk.rs:83-133`). Changer une phrase demande un développeur et une nouvelle image.

### 3.2 Façonner un notable

C'est le parcours le plus bloqué : **il n'existe aucun écran pour l'écrire**.

- **Citoyen promu** : sa définition est recalculée à partir du citoyen, sans rien lire de ce qu'un auteur aurait écrit
  (`src/client/settlers.rs:117-138`).
- **Second et Greffier** : même texte pour les deux, seul le titre change (`citizen.rs:275-283`). Dans le lore, le Second
  conseille et remplace le directeur ; le Greffier, délégué d'ARES Corp, arbitre les forfaits des ambulants et gère les
  tensions sociales.
- **Généralissimes** : même texte pour les dix, seul le nom de la filiale change (`citizen.rs:284-290`).
- **Directeur de site** : c'est le texte du maire dont on remplace le titre. Il « tient à ses habitants »
  (`src/client/embodiment.rs:118-121`, `:139-143`), alors que le lore en fait un pilastre qui répond des quotas. Il n'a pas
  non plus d'étiquettes de lore (`embodiment.rs:151-157`) : il ne connaît que le lore public, moins que son Greffier.
- **Lien mort** : la page d'un notable propose « Ouvrir son personnage » (`studio/src/pages/NpcPage.tsx:66-70`), mais sa clé
  `citizen:…` ou `notable:…` n'est pas dans les contenus du studio : « Introuvable »
  (`src/client/api.rs:981`, `behaviours.rs:121-127`).
- **Il peut disparaître** : un citoyen promu retourne à la foule après 7 jours sans un mot (`settlers.rs:37`, `:81`). Son nom
  et ses souvenirs restent, mais un texte d'auteur devrait survivre à ce retour, ce que rien ne prévoit.

### 3.3 Écrire un personnage majeur du lore

- **Un seul champ libre** : « Qui il est », 4 lignes à l'écran, 4 000 caractères au plus (`definition/Sections.tsx:70-79`,
  `src/client/definition.rs:17`). Histoire, relations, objectifs et arc y sont mélangés, et tout part au modèle.
- **« Ce qu'il sait » existe mais n'est pas affiché.** Le champ `knowledge` choisit les passages de lore
  (`src/llm/mod.rs:552-555`) ; aucun formulaire ne le propose. Un personnage créé au studio n'a donc que le lore public.
- **« Ce qu'il tait » n'existe pas.** Les pages `secret` ne sont jamais chargées, ce qui est voulu (`docs/NPC_LORE.md`,
  « Qui sait quoi »). Mais un auteur qui écrit un secret dans la personnalité **l'envoie au modèle**, et un joueur habile
  peut l'obtenir. Rien ne l'avertit.
- **Champs utiles cachés** : exemples de répliques, répliques qu'il ne dirait jamais, phrases d'attente
  (`src/llm/mod.rs:567-578`). Ils sont lus en jeu (`src/actions/llm_turn.rs:978-983`), mais réservés au YAML.
- **Relations** : l'onglet du même nom montre ce que le PNJ ressent pour des joueurs (`NpcPage.tsx:226`). Rien ne décrit ses
  liens avec d'autres personnages.
- **Arc** : la mécanique (faits, conditions, « une seule fois ») ne tient pas dans la durée.
  - Les faits posés par une réplique appartiennent **au PNJ, pas au joueur** : ce qu'un joueur débloque l'est pour tous
    (`dialogue_turn.rs:115-117`).
  - Ils repartent de zéro à chaque session du PNJ (`src/npc/state.rs:4-7`).
  - « Une seule fois par joueur » est gardé en mémoire seulement (`src/dialogue/mod.rs:634-635`) : oublié de même.
  - La confiance du joueur n'est pas une condition possible (`src/mind/model.rs:439-456`), alors qu'elle est déjà mesurée.
- **Saisie de code** : les changements d'état s'écrivent `has.quest = true` (`dialogue/Editor.tsx:691-714`) et les conditions
  d'une réponse `has.loyal_customer` (`Editor.tsx:617`).

### 3.4 Relire, tester, corriger, publier, revenir en arrière

- **« Parler à lui » ne montre pas le vrai personnage.** L'essai n'envoie que la personnalité (`src/client/api.rs:660-666`).
  Il manque, par rapport au jeu :
  - le lore : cherché pour « Voir le prompt envoyé » (`api.rs:709`), pas pour la réponse (`api.rs:682-691`) ;
  - le ton, les exemples et la langue unique, ajoutés seulement en jeu (`llm_turn.rs:959-985`) ;
  - les dialogues écrits, qui s'essaient ailleurs (`Talk.tsx:9-13`).
- **Le banc** cherche bien le lore, mais oublie lui aussi le ton, les exemples et la langue du personnage
  (`src/llm/eval.rs:177-197`). Les cas de l'auteur sont perdus en quittant la page (`Bench.tsx:25`).
- **Aucun essai avec un contexte** : première rencontre ou habitué, garde tout près, inspection, jour ou nuit.
- **Publication immédiate et inégale** : un dialogue enregistré change aussitôt en jeu ; la personnalité attend la prochaine
  entrée du PNJ (`src/client/content.rs:7-8`). Une même correction arrive donc en deux temps.
- **Retour en arrière morcelé** : la fiche, le comportement et chaque dialogue ont leur propre historique
  (`Editor.tsx:317-340`, `dialogue/Editor.tsx:418-428`). Rien ne rétablit « le personnage de mardi ».
- **Comparaison en YAML brut** (`ui/History.tsx:38-39`, `:136-150`).

### 3.5 Travailler à plusieurs

- **Pas de rôle de narrateur.** Seuls `admin` et `supervisor` modifient ; `moderator` ne fait que lire
  (`src/auth/mod.rs:28`, `:61-66` ; `api.rs:563-568`). Donner l'écriture à un narrateur, c'est lui donner aussi les
  suppressions, les réglages du modèle et la modération.
- **Un lecteur ne peut même pas essayer** : parler, jouer un dialogue ou lancer le banc sont des `POST`, donc refusés. Le
  message affiché est trompeur : « ouvrez le Studio par l'adresse du client (http://127.0.0.1:9500) » (`labels.ts:61-62`,
  `fr.ts:358`).
- **Historique sans auteur** : la table des versions n'a pas de colonne pour lui (`store.rs:87-95`), alors que l'API connaît
  déjà la personne connectée (`api.rs:573-576`).
- **Écrasement silencieux** : l'enregistrement n'envoie pas la version de départ (`behaviours.rs:141-150`). Deux personnes
  sur la même fiche : la seconde efface la première, sans avertissement.
- **Ni commentaire, ni état « à relire », ni regroupement** par village, faction ou arc. L'accueil liste tout à plat, avec
  une recherche (`pages/Hub.tsx:154-162`).

## 4. Constats transversaux

**Jargon visible.**

| Ce que lit le narrateur | Où | Proposition |
|---|---|---|
| « jetons », « repli(s) », « tours » en haut de l'accueil | `fr.ts:141`, `Hub.tsx:249` | Tableau de bord réservé au mode avancé |
| « LLM_ENABLED » | `fr.ts:157` | « Aucun modèle de langage n'est branché » |
| « persona », « prompt » | `fr.ts:861`, `:868`, `:705` | « personnalité », « ce que reçoit le modèle » |
| « Exporter en fichier YAML » | `fr.ts:368` | « Télécharger une copie » |
| Nom de dialogue sans espace ni accent | `fr.ts:467` | Titre libre, identifiant calculé |
| JSON des « opérations » (mode avancé) | `mind/More.tsx:30-44` | Laisser aux développeurs |

**Exemples hors du jeu ou du lore.** « Plat du jour : ragoût de racines » (`fr.ts:224`), alors que les repas ne sont pas joués
et que le lore parle de rations. L'aide à l'écriture demande « un jeu de science-fiction » sans un mot d'ARES ni de Tarsis 3
(`api.rs:861-864`).

**Import et export.** Seuls les modèles s'importent depuis l'écran (`Templates.tsx:51`). « Donner » un PNJ transmet sa mémoire,
pas sa fiche ni ses dialogues (`store.rs:638-654`). La sauvegarde complète est dans Réglages. Pas d'export lisible, pour
relire hors du studio.

**Aide.** Des phrases sous les champs, souvent bonnes. Ni guide, ni visite, ni lien vers la documentation du lore.

**Accessibilité.** Bonne base : onglets au clavier, lien d'évitement, choix d'une réplique sans souris
(`dialogue/Editor.tsx:334-352`). À reprendre : thème sombre unique (`styles.css:23`), emploi du temps en cases d'une lettre
décrites par une simple infobulle (`Sections.tsx:243-250`), exemples sans étiquette (`dialogue/Editor.tsx:520-521`), « sinon »
non traduit en anglais (`dialogue/model.ts:76`).

**Cohérence du lore.** Les pages locales disent bien « Tarsis 3 ». La documentation en ligne décrit les Généralissimes comme
dirigeants des filiales locales, ce que le studio et les données respectent. L'écart principal est le ton du directeur (3.2).

## 5. Propositions par lots

Taille relative : petit, moyen, gros. Chaque lot se livre seul, sauf dépendance indiquée. Rien ne va dans la gateway, ni ne
touche aux missions.

> **Fait le 2026-12-27** (à voir en vrai avec une nouvelle image `npc-client`) :
> - **Rôles** (lot C) : `narrator` écrit et essaie, `narration_lead` publie (Keycloak, dev seulement). Ni l'un ni l'autre n'a les
>   réglages, la mémoire des PNJ ou la modération. `src/client/api/proposals.rs` (`door`).
> - **Proposer, relire, publier** (lot C) : ce qu'un narrateur enregistre est une proposition, à lui, jouée dans son essai
>   mais pas en jeu. Page « À relire » : ce qui change, publier (dialogues d'abord), demander une correction, retirer.
> - **Coulisses** (lot G, en partie) : histoire, secrets, notes ; ôtés de toute lecture pour qui n'est pas de la narration.
> - **Ce qu'il esquive** (lot G, en partie) : sujets et réponses écrites, joués en premier, même sans modèle.
> - **Portraits de notables** (lot E) : par fonction, fonction et lieu, ou personne (`src/client/portrait.rs`). Le
>   directeur d'un village est reconnu par sa fonction, son village ou son nom.
> - **Dialogues orphelins** (M1) : supprimer un personnage emporte son comportement et ses dialogues que personne d'autre n'utilise.
>
> - **Essayer une proposition** (lot C) : dans « À relire », un responsable parle au personnage avec ce que son auteur propose.
> - **Révéler un secret** (lot G) : derrière un sujet esquivé, ce qu'il faut pour le gagner et ce qu'il dit alors. Il n'est
>   confié qu'à ce joueur. Page « Histoire » : combien de joueurs le savent ; un responsable en fait un fait du monde, que
>   tous les PNJ savent et disent (`src/dialogue/story.rs`, `src/client/api/story.rs`).
> - **Arc** (lot G) : « Son histoire avec un joueur », par étapes ; on ne revient jamais en arrière.
> - **Lore** (lot D) : page « Lore » en lecture, avec qui sait quoi ; « Ce qu'il sait du monde » dans la fiche.
> - **Finitions** (lots H, I, J en partie) : télécharger, recréer ou reprendre un personnage entier ; mots du métier de la
>   narration plutôt que ceux du code ; six modèles tirés du lore (`config/templates/`).
>
> Le fichier d'un personnage contient ses coulisses et ses secrets, pour qui a le droit de les lire : il se garde entre
> narrateurs. « Enregistrer comme modèle » ne les emporte pas.
>
> Reste : le lot F (la voix des habitants), les relations entre personnages (lot G), les étiquettes, les filtres et la
> version à imprimer (lot J), et la relecture des six modèles par la narration.

### Priorité 1 : pouvoir s'en servir sans danger

**Lot A. Un essai fidèle, et « muet sans modèle » signalé** (moyen)
- *Bénéfice* : ce que l'auteur entend au studio est ce que le joueur entendra.
- *Contenu* : une seule conversation d'essai, qui passe par les dialogues écrits puis par le modèle, avec ton, langue et
  lore. Chaque réplique indique sa source. Interrupteur « sans modèle ». Avertissement sur les répliques sans texte de
  secours et les réponses sans mot-clé. Cas du banc gardés avec le personnage.
- *Fichiers* : `src/client/api.rs`, `src/actions/llm_turn.rs` (sortir la composition de la personnalité pour la partager),
  `src/llm/eval.rs`, `studio/src/character/Talk.tsx`, `Bench.tsx`, `studio/src/dialogue/model.ts`, `client-openapi.yaml`.
- *Dépendances* : aucune.
- *Fait le 2026-12-27* : essai unique (dialogues écrits puis modèle, ton, langue du joueur, lore), source de chaque réplique,
  « Sans modèle de langage », avertissements dans l'éditeur de dialogues, banc avec le ton. *Reste* : l'accueil d'un joueur qui
  arrive, les dialogues non enregistrés, les conditions sur les besoins et le monde, les cas du banc gardés avec le personnage.

**Lot B. Travailler à plusieurs sans se marcher dessus** (moyen)
- *Bénéfice* : on sait qui a écrit quoi, et personne n'efface un collègue.
- *Contenu* : auteur de chaque version ; version de départ envoyée à l'enregistrement, avec un choix « voir les
  différences / garder la mienne / reprendre la sienne » (et « garder les deux » si les parties changées diffèrent) ;
  rôle **narrateur** (écrit et essaie, sans modération, réglages ni
  suppression définitive) ; essais ouverts aux lecteurs ; message de refus juste.
- *Fichiers* : `src/client/store.rs` (colonne, en SQLite et PostgreSQL), `src/client/api/behaviours.rs`, `src/client/api.rs`,
  `src/client/api/mcp.rs` (mêmes droits), `src/auth/mod.rs`, `studio/src/ui/History.tsx`, `studio/src/labels.ts` ; rôle
  Keycloak dans le dépôt `kubernetes`.
- *Dépendances* : décision sur les droits (question 1).
- *Fait le 2026-12-27* : auteur de chaque version, conflit signalé avec un choix. *Reste* : voir les différences au moment du
  conflit, rôle narrateur dans Keycloak, essais ouverts aux lecteurs.

**Lot C. Brouillon, relecture, publication** (gros)
- *Bénéfice* : on écrit pendant des jours sans rien changer en jeu, puis tout arrive ensemble.
- *Contenu* : états « brouillon », « à relire », « publié » ; un **personnage publié est un ensemble** (fiche, comportement,
  dialogues) rétabli en une fois ; commentaires ; comparaison en phrases (« sa réplique d'accueil a changé ») ; date de prise
  d'effet affichée.
- *Fichiers* : `src/client/store.rs`, `content.rs`, `api/behaviours.rs`, `mod.rs` (création des PNJ depuis le publié
  seulement), `studio/src/character/Editor.tsx`, `NewCharacter.tsx`, `ui/History.tsx`, `pages/Hub.tsx`.
- *Dépendances* : lot B.

### Priorité 2 : écrire le monde

**Lot D. Le lore dans le studio** (moyen)
- *Bénéfice* : l'auteur lit le lore à côté de sa page et règle ce que son personnage sait.
- *Contenu* : page « Lore » en lecture et recherche ; dans la fiche, « Ce qu'il sait » par sujets cochables, avec un
  aperçu (« si on lui parle de la mine, il sait… ») ; champs cachés affichés (exemples, « il ne dirait jamais », attente) ;
  aide à l'écriture nourrie du lore public. Les pages secrètes restent hors du client : le studio ne les montre pas.
- *Fichiers* : `src/llm/lore.rs`, `src/client/api/behaviours.rs`, `studio/src/definition/Sections.tsx`, nouvelle
  `studio/src/pages/Lore.tsx`.
- *Dépendances* : lot A pour que l'essai en tienne compte.

**Lot E. Les notables s'écrivent** (gros)
- *Bénéfice* : chaque Greffier, chaque Généralissime devient quelqu'un.
- *Contenu* : un **portrait d'auteur**, gardé et versionné comme le reste, posé par-dessus ce que le jeu calcule. Trois
  portées, de la plus large à la plus précise : une fonction (« tout Greffier »), une fonction dans un lieu ou une filiale
  (« Généralissime d'ARES Mining »), une personne. Le jeu garde nom, visage, poste et journée. Des dialogues peuvent s'y
  attacher. Un portrait de personne survit à son retour dans la foule.
- *Premier pas livrable seul (petit)* : textes distincts pour Second, Greffier et Directeur, étiquettes de lore du
  directeur, lien mort retiré.
- *Fichiers* : `src/client/content.rs` (nouveau genre), `citizen.rs`, `settlers.rs`, `embodiment.rs`, `brain.rs`, nouvelle
  page « Notables ».
- *Dépendances* : lot B conseillé.

**Lot F. La voix des habitants, éditable** (moyen)
- *Bénéfice* : les narrateurs donnent le ton des villages, là où les joueurs parlent le plus.
- *Contenu* : sortir du code les caractères, pensées par statut, métiers, rumeurs du moment et réponses sans modèle, par
  langue ; page « Habitants » avec aperçu (« ambulante, mine, méfiante : voici ce qu'elle dirait »). Les listes de **noms** ne
  bougent pas : le jeu tire les mêmes dans le même ordre (`citizen.rs:356`).
- *Fichiers* : `src/client/citizen.rs`, `src/npc/small_talk.rs`, `src/npc/lines.rs`, un fichier livré dans `config/`, studio.
- *Dépendances* : lot B conseillé.

**Lot G. La fiche de personnage majeur** (gros)
- *Bénéfice* : histoire, liens, secrets et arc ont chacun leur place, et le secret ne fuit pas.
- *Contenu* :
  - *Pour l'équipe seulement*, jamais envoyé au modèle : histoire complète, intentions, secrets, notes.
  - *Ce qu'il joue* : résumé court envoyé au modèle.
  - *Relations* : liens vers d'autres personnages, et ce qu'il en dit en public.
  - *Ce qu'il esquive* : sujets et phrases d'esquive écrites, sans le contenu du secret.
  - *Arc* : étapes en langage courant, traduites en conditions ; faits **par joueur et conservés** ; confiance du joueur
    utilisable comme condition. Une révélation passe toujours par une réplique écrite.
- *Fichiers* : `src/client/definition.rs`, `store.rs`, `src/dialogue/mod.rs`, `src/actions/dialogue_turn.rs`,
  `llm_turn.rs`, `src/mind/model.rs`, `studio/src/character/`, `studio/src/ui/Conditions.tsx`.
- *Dépendances* : lots A et C ; question 4.

### Priorité 3 : confort

**Lot H. Parler la langue des narrateurs** (petit) : le tableau du §4 (jargon et exemples), tableau de bord en mode avancé,
« Mes PNJ » renommé « Personnages » sur le studio du cluster, champs d'accessibilité. Fichiers : `studio/src/locales/`,
`Hub.tsx`, `Sections.tsx`, `dialogue/`. Aucune dépendance : **à faire en premier, c'est rapide**.

**Lot I. Modèles de départ tirés du lore** (petit) : ambulante, réfugié d'Icare, ouvrière titulaire, contremaître,
patrouilleur, cadre, chacun avec un dialogue qui tient sans modèle. Fichiers : `config/client/`, `config/dialogues/`. Les
textes sont à écrire ou valider par la narration.

**Lot J. Échanger et retrouver** (moyen) : import et export d'un personnage entier, version lisible à imprimer ou à relire,
étiquettes (village, faction, arc) et filtres. Fichiers : `behaviours.rs`, `Templates.tsx`, `Hub.tsx`. Après le lot C.

**Ordre conseillé** : H et I avec le premier pas de E, puis A, B, C, D, E, F, G, J.

## 6. Croquis des écrans clés

**Accueil : les personnages de l'équipe** (lots B, C, J)

```
Personnages   Notables   Habitants   Lore   Modèles             [ + Nouveau personnage ]
Chercher…            Village [tous v]   Faction [tous v]   État [à relire v]
------------------------------------------------------------------------------------------
Personnage          Fonction            État         Dernière modification
Personnage A        Greffier            À relire     hier, par Camille      2 commentaires
Personnage B        Ouvrière titulaire  Publié (v7)  lundi, par Noor
Personnage C        Personnage majeur   Brouillon    il y a 1 h, par Lou    muet sans modèle (3)
```

**Fiche d'un personnage majeur** (lots D, G)

```
< Personnages   Personnage C        BROUILLON   En jeu : version 4   [Essayer] [Demander une relecture]
[ Qui il est ] [ Histoire et secrets ] [ Relations ] [ Ce qu'il sait ] [ Dialogues ] [ Arc ] [ Journée ]
------------------------------------------------------------------------------------------
HISTOIRE ET SECRETS      Réservé à l'équipe : jamais envoyé au jeu ni au modèle.
  Son histoire     [                                                              ]
  Ce qu'il cache   [                                                              ]
------------------------------------------------------------------------------------------
CE QU'IL ESQUIVE         Le modèle reçoit le sujet et l'esquive, pas la vérité.
  Sujet [ les convois de nuit ]   Il répond [ « Tu poses trop de questions. »     ]
  Il en parle quand : [ le joueur a sa confiance ] et [ l'étape 2 de l'arc est faite ]
      -> réplique écrite « L'aveu »  [Ouvrir]
```

**Essai de conversation** (lot A)

```
ESSAYER   Joueur : [ première rencontre v ]  Lieu : [ dépôt v ]  [x] garde tout près  [ ] sans modèle
------------------------------------------------------------------------------------------
Vous   Bonjour, tu travailles ici ?
Lui    Au dépôt, oui. Fais vite.                 réplique écrite « Accueil »      [Corriger]
Vous   Qui commande le village ?
Lui    Le directeur de site. Moi, je range.      modèle + lore « Qui commande »   [Corriger]
Vous   Et les convois de nuit ?
Lui    Tu poses trop de questions.               esquive                          [Garder ce cas]
```

**Notables** (lot E)

```
NOTABLES    Portrait de : [ Greffier v ]   Où : ( ) partout  (•) ce village  ( ) cette personne
------------------------------------------------------------------------------------------
Fixé par le jeu      nom, visage, poste, journée, logement
Écrit par vous       Il connaît chaque ambulant par son numéro, jamais par son nom.
Hérité de « tout Greffier »   ton sec, tient le registre              [Voir] [Remplacer ici]
```

## 7. Questions à trancher

**Décidé par l'utilisateur le 2026-12-27**

- Question 1 : tout narrateur écrit et essaie, un responsable publie. Sur le client du cluster, les droits viennent de Keycloak.
- Question 4 : les secrets d'un personnage sont dans la base du client, lisibles des seuls narrateurs.
- Question 6 : les deux. La relation (confidences, confiance, choix) avance par joueur ; les faits du monde sont communs, et c'est
  le responsable narration qui fait passer un secret découvert à un fait du monde, jamais un joueur.
- Question 5 : pour le moment, un personnage écrit par la narration ne peut pas mourir (il peut perdre son poste).
- Question 2 : la référence est le studio, avec un export de sauvegarde régulier.
- Question 3 : pour cette version, le studio lit le lore sans le modifier et règle ce que chaque PNJ en sait.
- Question 7 : relecture et notables sur le studio du cluster seulement, pas chez les joueurs pour le moment.
- Pas encore d'équipe pour l'essayer : un agent joue le narrateur.

1. **Droits.** Qui publie : tout narrateur, ou un responsable qui relit ? *Conseil : tout narrateur écrit et essaie, un
   responsable publie.*
2. **Où vit la vérité ?** Studio seul, ou export régulier vers un dépôt relu par l'équipe ? *Conseil : le studio, avec
   export de sauvegarde.*
3. **Lore.** Les pages restent-elles écrites dans le dépôt et la documentation, le studio ne faisant que les lire ?
   *Conseil : oui pour commencer.*
4. **Secrets d'un personnage.** Peuvent-ils être gardés dans la base du client, visibles des seuls narrateurs, ou restent-ils
   hors du studio comme `secrets.md` ? Aujourd'hui, tout modérateur lit tout le contenu. *Conseil : dans la base, avec une
   lecture réservée aux narrateurs, jamais dans un export de personnage.*
5. **Notables.** Un notable écrit par un auteur peut-il encore retourner à la foule après 7 jours de silence, mourir ou perdre
   son poste ? *Conseil : oui pour le poste, non pour la personne, avec un nombre limité de personnages protégés.*
6. **Arc.** Un arc avance-t-il pour chaque joueur séparément, ou pour tout le monde ? *Conseil : par joueur ; un événement
   commun est un autre sujet.*
7. **Studio des joueurs.** Le même studio sert aux joueurs avec leur propre client. Relecture et notables doivent-ils n'exister
   que sur celui du cluster ? *Conseil : oui.*

## 8. Non vérifié

- Le studio n'a pas été ouvert : les frictions d'affichage (place, lisibilité, contrastes) sont déduites du code.
- Aucun essai de modèle : l'effet du lore et du ton manquants sur les réponses est supposé, pas mesuré ici.
- Les droits réels des comptes Keycloak n'ont pas été consultés ; seules les règles du code l'ont été.
- La documentation en ligne du lore a été lue par un outil qui résume ; les fonctions citées sont à confirmer par la
  narration. Seules les deux pages ARES et l'introduction ont été lues.
- Aucun narrateur n'a été interrogé : une séance d'observation d'une heure avec deux d'entre eux vaudrait mieux que
  plusieurs de ces suppositions.
