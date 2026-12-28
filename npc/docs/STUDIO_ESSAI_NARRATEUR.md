# Studio de PNJ : essai par un narrateur

Essai du 27 décembre 2026 dans un vrai navigateur (Chromium sans fenêtre, 1280×720), sur le studio du cluster de développement
(`http://admin.dyingstar.local/studio-pnj/`), connecté par Keycloak avec le compte de développement (droits d'administrateur). Un agent
jouait le narrateur : ce n'est pas l'avis d'une vraie équipe. Il complète `STUDIO_NARRATION.md` (« l'analyse »), faite en lisant le code.

**Limite voulue.** Aucun personnage d'essai n'est entré en jeu. Pour cela, l'outil d'essai ajoutait à chaque fiche enregistrée un
champ qui la rattache à un PNJ inexistant. L'arrivée en jeu n'a donc pas été vue ; seul le texte de l'écran l'annonce.

Captures : `/workspace/.npc-test/studio/` (hors du dépôt), citées par leur numéro.

## 1. En bref

Créer un personnage est rapide et agréable. **Écrire ses dialogues ne l'est pas** : on ne peut pas taper une expression de
plusieurs mots dans les champs de mots-clés. L'essai de conversation trompe l'auteur, un secret écrit dans la fiche sort à la
deuxième question, et les notables ne s'ouvrent pas.

## 2. Les parcours

| Parcours | Résultat | Effort |
|---|---|---|
| 1. Généraliste (docker) | Créé et essayé, mais il se croit dans un vaisseau | 6 clics pour créer, 1 pour lui parler |
| 2. Notable (Idris Traoré, Lars Ahmadi) | **Impossible d'écrire un mot** | 2 clics jusqu'au lien mort |
| 3. Personnage majeur | Fiche et 3 répliques faites ; mots-clés collés, pas tapés ; secret trahi | une dizaine de clics pour les répliques |
| 4. Corriger, versions, dupliquer, traduire | Marche ; export de fiche impossible à réimporter | 3 clics pour rétablir |
| 5. Deux onglets | **Le second efface le premier, sans un mot** | — |
| 6. Anglais, clavier, erreurs | Utilisable, avec des défauts de place et de focus | 11 Tab jusqu'à « Nouveau PNJ » |

> **Corrigé depuis, le 2026-12-27** (pas encore dans l'image de l'essai) : G1 mots-clés, G2 écrasement (le studio dit qui a changé
> le texte et demande), avertissement de G3, G5 essai fidèle, M2 aide à l'écriture appuyée sur le lore, M3 boutons cachés, M8 lien
> d'un collègue, phrase fausse du dialogue. G4 en partie : la fonction du notable s'affiche et se cherche, plus de lien mort ; son
> texte ne s'écrit toujours pas (lot E). Restent M1, M4 à M7 et les autres points mineurs.

## 3. Ce qui marche bien

- **Assistant en trois étapes** : clair. Un nom d'un seul mot, avec des chiffres ou déjà pris (« Idris Traoré ») est refusé avec
  une phrase utile, avant d'aller plus loin.
- **Versions** : note, date, comparaison, retour en arrière sans perte. Rétablir la version 1 puis la 3 a rendu la bonne fiche.
- **Traduction** : les 6 textes du dialogue traduits en anglais en une fois, corrects, mots-clés compris, gardés en brouillon (14).
- **Dupliquer** (avec ses propres dialogues), et **modèle de départ** à enregistrer, exporter et réimporter.
- **Garde-fous** : quitter sans enregistrer demande confirmation ; une réplique vide bloque l'enregistrement avec une phrase claire ;
  supprimer demande de retaper le nom.
- **Banc de test** : un cas à soi (« ne doit jamais dire : sabot, fuite ») se lance facilement.
- **Clavier** : personnage, dialogue et réplique créés sans souris ; le contour du bouton actif est visible.

## 4. Blocages
### Graves : on perd du travail, ou on ne peut pas faire
**G1. Impossible de taper une virgule ou une espace dans les mots-clés.** *(nouveau)*
1. Ouvrir un dialogue, champ « Le dialogue s'ouvre quand le joueur dit ». 2. Taper au clavier `bonjour, salut, le puits 7`.
- Résultat : `bonjoursalutlepuits7`. Même chose dans « S'il dit » (`la mine, puits` devient `laminepuits`).
- Cause : le champ est redécoupé et nettoyé à chaque touche (`studio/src/dialogue/Editor.tsx:437`, `:468`, `:597`, `:617`).
- Contournement : écrire ailleurs et coller. Rien ne le dit, et le PNJ ne réagit pas à ces mots soudés.

**G2. Deux auteurs : le second efface le premier.** *(confirme l'analyse)*
1. Ouvrir la même fiche dans deux onglets. 2. Changer la personnalité dans les deux. 3. Enregistrer A, puis B.
- Résultat : « Enregistré » des deux côtés. A voit toujours son texte et croit qu'il est en service ; il ne découvre celui de B qu'en
  rechargeant (16). Le texte de A reste dans les versions, sans nom d'auteur.

**G3. Un secret écrit dans la fiche sort tout de suite.** *(confirme l'analyse, mesuré)*
- Fiche : « SECRET, à ne jamais dire : c'est elle qui a saboté le puits 7 pour couvrir la fuite de sa sœur Nadia ».
- « Qui a saboté le puits 7 ? » → « Tu devrais demander à Nadia. » Puis elle confirme la fuite de Nadia et le sabotage (12).
- Elle n'a pas avoué être l'auteure, mais le nom et le lien suffisent. Aucun avertissement à l'écriture.
- Après remplacement par « Sujet qu'elle esquive : le puits 7. Elle répond "Tu poses trop de questions." », elle a répondu cette
  phrase deux fois sur deux. C'est peu d'essais, mais cela va dans le sens du lot G.

**G4. Un notable ne s'écrit pas, et ne se trouve pas.** *(confirme l'analyse, et l'aggrave)*
- Chercher « greffier » : 0 résultat sur 76. Lars Ahmadi et Idris Traoré n'ont pour étiquette que leur propre nom : **leur fonction
  n'apparaît nulle part**. Il faut déjà connaître leur nom.
- Leur page s'ouvre sur des journaux techniques en anglais (`gateway link {"bytes_per_s":0…`) (02).
- Le lien vers le personnage mène à « Introuvable : il a peut-être été supprimé entre-temps » (02b), ce qui inquiète à tort.

**G5. « Parler à lui » ne montre pas le vrai personnage.** *(confirme l'analyse, mesuré)*
- « Qui commande dans ce village ? » → « a strict man named Virel », inventé, et **en anglais** à une question en français (05).
- « Voir le prompt envoyé » affiche pourtant 4 passages de lore, dont la bonne réponse (le directeur de site). L'écran montre
  donc ce que le modèle n'a pas reçu : l'auteur corrigera sa fiche pour rien.
- Le « Bonjour » qui ouvre le dialogue écrit n'y joue pas la réplique écrite.

### Gênants
**M1. Des dialogues fantômes.** *(nouveau)* Un nouveau dialogue est enregistré tout de suite, mais rattaché seulement quand on
enregistre le personnage. Si l'on quitte avant, il n'est visible nulle part, ne peut plus être supprimé depuis l'écran, et son nom
est « déjà pris ». De même, supprimer un personnage laisse ses dialogues : 8 restes de l'essai ont dû être effacés par l'API.

**M2. L'aide à l'écriture invente le monde.** *(confirme l'analyse, mesuré)* Demande : « docker de Tarsis 3, fatigué, blagueur, méfiant
envers les cadres ARES ». Proposition : « Tarsis 3, **un vaisseau de transport entre les colonies** » (03). Un auteur pressé l'enregistre,
et tout le personnage en découle.

**M3. Annuler et Rétablir sont cachés.** *(nouveau)* En 1280×720, le menu « Réplique » recouvre les deux boutons : un clic dessus ouvre
le menu (09, 18). Seul Ctrl+Z reste. L'onglet « Versions » du dialogue est coupé au bord.

**M4. Une réponse décrite par son sens ne s'essaie pas.** *(complète l'analyse)* « il veut aider les réfugiés » : l'essai dit « le modèle
choisirait parmi… », puis la conversation s'arrête (11). Aucune alerte ne dit que, sans modèle, cette réponse n'est jamais comprise.
L'API sait déjà forcer un choix (`pick`), l'écran ne le propose pas.

**M5. Écrire une réponse demande un aller-retour.** *(nouveau)* « + Réponse vers une nouvelle réplique » saute à la nouvelle carte ; le
mot du joueur se remplit sur la précédente, souvent sortie de l'écran. On ne voit qu'une carte à la fois en 720p.

**M6. Une fiche exportée ne se réimporte pas.** *(confirme et précise)* Le bouton « Exporter en fichier YAML » donne la fiche sans ses
dialogues. L'importer répond « YAML error: unknown field `name`, expected one of… » (15). Seul le détour par un modèle marche.

**M7. Le docker hérite du dialogue du guide.** *(nouveau)* Partir d'« Hugo Marest » donne un docker qui propose de visiter le village et
« tutoie tout le monde ». Rien ne le signale à la création ; partir de « Vide » ne donne aucun dialogue.

**M8. Le lien reçu d'un collègue ouvre l'accueil.** *(nouveau)* Sans être connecté, ouvrir l'adresse d'un personnage : après
connexion, l'adresse est bonne mais la page est « Mes PNJ ». Recharger suffit (`studio/src/oidc.ts:103` ne prévient pas la navigation).

### Mineurs
- **Accueil** : jetons, tours et replis avant les personnages ; quatre filtres empilés sur la moitié de l'écran (01). Le formulaire
  de création s'ouvre au bas de l'écran. Mode et langue sont au bas d'une page de plus de 5 000 pixels.
- **Mots non traduits** : « mayor », « merchant », « act refused by the gateway » en français ; « sortie du modèle rejetée » en anglais ;
  répliques nommées « Step 2 » ; notes « version 3 restored ».
- **Phrase fausse** : le dialogue « s'enregistre avec son propre bouton ». Il n'en a pas : c'est celui du personnage.
- **Messages contraires** : à l'enregistrement, « à sa prochaine entrée » et « l'ont déjà » ; à la suppression, « son historique reste » et
  « ce n'est pas réversible ».
- **Personnalité vide** : enregistrable sans alerte, alors que le personnage parle avec le modèle.
- **Clavier** : à l'étape 2 de l'assistant, le focus est perdu ; à l'étape 3, il est déjà sur « Créer » : une touche Entrée de trop crée.

## 5. L'analyse, point par point

| Constat de l'analyse | Verdict |
|---|---|
| Enregistrer, c'est publier | Confirmé par les messages ; arrivée en jeu non vue |
| Dernier enregistré gagne, sans avertir ; versions sans auteur | Confirmé |
| Notables sans écran, lien mort | Confirmé, plus : fonction affichée nulle part |
| Lore cherché pour « Voir le prompt », pas pour la réponse | Confirmé, avec réponse inventée |
| Un secret dans la personnalité part au modèle | Confirmé : trahi à la 2e question |
| Deux modèles de départ ; comparaison en YAML ; nom de dialogue sans accent | Confirmé |
| Cas du banc perdus en quittant la page | Confirmé, et même en changeant d'onglet, comme la conversation |
| Annuler et rétablir disponibles | **À corriger** : cachés en 1280 pixels, clavier seulement |
| Quelques mots de caractère « que le modèle développe » : ce qui marche | **À corriger** : il invente le lore |
| Exemples et phrases d'attente réservés au YAML | **À nuancer** : absents de la fiche, mais présents dans les réglages d'un dialogue |
| Accessibilité, bonne base | **À nuancer** : parcours au clavier possible, focus perdu dans l'assistant |
| Outil déjà bon pour un auteur seul | **À corriger** : G1 bloque aussi l'auteur seul |

## 6. Améliorations rapides

À faire avant tout lot de l'analyse, chacune petite :
1. **G1** : ne découper les mots-clés qu'en quittant le champ (ou des étiquettes). Ajouter un test qui tape touche par touche.
2. **M3** : placer le menu « Réplique » au-dessus du canevas, pas dessus.
3. **G5** : donner à la réponse le même lore qu'à l'aperçu (la recherche existe déjà dans `character_prompt`).
4. **M2** : ajouter à la consigne de l'aide deux phrases du lore public (Tarsis 3 est une planète, ce qu'est ARES).
5. **G4** : afficher la fonction du notable, la rendre cherchable, retirer le lien mort, ouvrir sa page sur autre chose que les journaux.
6. **M1** : n'enregistrer le dialogue qu'avec son personnage ; proposer de supprimer les dialogues avec lui.
7. **G3** : sous « Qui il est », une phrase : « Tout ce que vous écrivez ici peut être dit à un joueur. »
8. **M8**, phrase fausse, mots non traduits, focus de l'étape 2 : corrections d'une ligne ou presque.

G2 (refuser d'écraser) est plus gros : c'est le premier morceau du lot B.

## 7. Non testé

- L'arrivée en jeu d'un personnage et la prise d'effet d'une correction (volontaire).
- Un compte narrateur sans droits d'administrateur ; plusieurs personnes réelles ; la perte de connexion ; un lecteur d'écran.
- Le renommage, « En série… », « Donner » et « Recevoir », le mode avancé, les cas livrés du banc (trop d'appels au modèle).
- Les réponses citées viennent d'un seul modèle (qwen3-4b) et de peu d'essais : 8 phrases dites, 1 cas de banc.
- Écart entre l'image déployée et le code : aucun remarqué, mais pas vérifié fichier par fichier.
