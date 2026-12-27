# Dialogues des PNJ : arbres écrits par les maîtres du jeu (conception)

Statut : **fait, avec et sans modèle, conditions et envoi en direct** (2026-11-28) : format, lecture et validation, déroulé sur le texte
libre des joueurs, branchement dans `llm_turn`, effets lus par l'esprit. Code :
`src/dialogue/` ; exemple livré : `config/dialogues/village_guide.yaml` (l'exemple ci-dessous,
une cantine, est illustratif : le jeu n'a pas encore de repas).

## 1. Principe (choix du 2026-11-28)

- Le joueur **écrit librement** dans le chat, comme aujourd'hui : rien à faire côté Godot.
- Chaque nœud est **mixte** : `say` est dit mot pour mot (scénario), `llm` est une
  **consigne** que le modèle formule avec la persona du PNJ, en ne donnant que les
  `facts` du nœud. Les deux ensemble : avec un modèle, la consigne est formulée (le
  `say` lui sert d'exemple) ; sans modèle, ou s'il échoue, le `say` est dit.
- **Sans modèle**, les arbres se jouent quand même (action `dialogue`, ajoutée d'office
  à un PNJ qui a des dialogues) : les mots choisissent les branches, les répliques
  écrites sont dites, une consigne sans `say` laisse le PNJ muet mais l'arbre avance.
  Avec un modèle actif, c'est `llm_turn` qui les joue ; l'état est partagé, rien ne se
  perd si l'admin coupe le modèle en pleine conversation.
- Le **style** d'un dialogue (ton, exemples d'échanges) nourrit le modèle **en tout
  temps**, dans l'arbre et en dehors : c'est la façon de parler du PNJ.
- La **langue** du PNJ vient de ses dialogues : `style.language` (ex. `français`, `la langue des mineurs`).
  Les mots qui ouvrent un arbre (`match`) sont de cette langue, et le modèle qui comble les trous entre
  les arbres la parle aussi, quelle que soit celle du joueur (exception à la règle « répondre dans la
  langue du joueur », `LlmConfig::language_line`). `llm.language` du personnage, s'il est donné, passe
  avant. Sans langue déclarée, il répond dans celle du joueur. Aucun dialogue livré n'en déclare une.
  **Décision (12 décembre 2026) :** la langue du joueur n'est pas devinée : c'est le **client du jeu (Godot)
  qui l'envoie**, les PNJ se calent sur la langue de Godot. Le champ exact du message est à négocier avec
  l'équipe Godot ; tant qu'il n'existe pas, le modèle suit la langue de la phrase du joueur (règle du prompt).
  **Traduction à froid** (fait : format, traduction, studio ; pas branché sur la langue du joueur, qui attend le
  champ de Godot) : voir la section 7.
- Un nœud peut apprendre un secret au joueur qui l'entend (`effects: { knows.puits_7: true }`) :
  c'est gardé pour lui seul, pas dans l'esprit du PNJ.
- Un nœud peut poser des faits `has.*` dans l'esprit du PNJ (`docs/NPC_CERVEAU.md`) :
  une conversation peut donc faire naître un but (une course, une quête).
- Les données restent au client (fichiers, SQLite) ; la gateway ne fait que relayer.

## 2. Format

```yaml
format_version: 1
id: canteen_menu                 # unique parmi les dialogues
style:
  tone: chaleureuse, un peu bavarde
  examples:
    - { player: "Salut", npc: "Salut mon grand ! T'as faim ?" }
start:
  match: [menu, "a manger"]      # mots ou expressions qui l'ouvrent
  intent: le joueur demande ce qu'il y a à manger   # pour le modèle, si aucun mot
  node: menu
  once: false                    # une seule fois par joueur
  when: ["need.hunger < 80", "!done.canteen_menu"]   # conditions (toutes)
nodes:
  menu:
    llm: Annonce le plat du jour  # ou `say: "…"` (l'un ou l'autre)
    facts: ["Plat du jour : ragoût de racines"]
    choices:
      - { match: [oui], intent: il accepte, to: serve }
      - { match: [credit], intent: il veut payer plus tard, to: ardoise, when: [has.client_fidele] }
    otherwise: { llm: "Repose la question" }   # sinon : reste ici ; sans : sort de l'arbre
  serve:
    say: "Installe-toi."
    emote: yes                   # un geste de la roue d'émotes, joué avec la réplique
    effects: { has.repas_servi: true }
    end: true
```

**Gestes (`emote`)** : un nœud peut jouer un geste de la roue d'émotes du jeu avec sa réplique, avec ou sans modèle.
Seuls les gestes que la gateway laisse passer sont acceptés (`yes`, `no`, `surprise`, `celebration`, `crying`, `rage`,
`dance`, `drink`) ; tout autre fait refuser le fichier à la lecture. Non vérifié en jeu : on ignore encore si le
geste d'un PNJ est vu des autres joueurs (`docs/NPC_LLM_ACTIONS.md`).

**Répliques d'ambiance (`barks`)** (G6) : dans un fichier de dialogue, `barks: { greeting: [...], busy: [...] }` écrit
des phrases courtes dites **sans modèle ni arbre** : `greeting` à l'arrivée d'un joueur (PNJ sans modèle, ou dont le
modèle n'a pas de place ou échoue), `busy` quand le modèle ne peut pas répondre (avant les `busy_lines` du personnage).
La variante dite le moins récemment passe en premier, jamais la même avant 10 minutes ; un joueur salué ne l'est
plus avant 10 minutes. Seules ces deux occasions existent (les autres, météo ou plainte, n'ont pas encore de
déclencheur dans le jeu). Pas encore traduites par le studio.

## 3. Déroulé

1. Hors dialogue, une phrase qui contient un mot de `start.match` ouvre l'arbre ; sinon,
   si des arbres ont une `intent`, le modèle dit laquelle la phrase veut dire (ou aucune).
2. Dans un dialogue, la réponse du joueur choisit la branche par ses mots (sans casse ni
   accents, mots entiers ; le pluriel en « s » ou « x » vaut le singulier pour un mot de 4
   lettres ou plus : « épées » ouvre « epee » ; les fautes de frappe sont tolérées sans modèle : une lettre en trop, en moins, changée ou deux voisines inversées pour un mot de 5 à 8 lettres, deux pour 9 et plus, aucune pour les mots courts — « mision » ouvre « mission », « oui » ne se confond pas avec « ou ») ; à défaut, le modèle classe la phrase parmi les `intent` des
   choix (sortie JSON contrainte, délai court).
3. Rien ne convient : `otherwise` (redemander, ou aller ailleurs), sinon la conversation
   habituelle reprend la main.
4. Une conversation laissée 5 min est close.

**Conditions** (`when:` de l'ouverture et des choix, toutes requises) : les entrées de
l'esprit (`need.*`, `shift.*`, `want.*`, `at.*`, `role.*`, `hour`, `invited`), les faits
posés par les dialogues (`has.*`), et `done.<dialogue>` (ce joueur a mené ce dialogue à
son terme). L'histoire du joueur avec ce PNJ compte aussi : `trust` (confiance, -100 à 100),
`days` (jours où ils se sont parlé), `stage` (étape de l'arc), `knows.<secret>` (secret confié
à ce joueur) et `world.<fait>` (fait connu de tous). Syntaxe : `trust >= 40`, `!knows.puits_7`,
`has.x`, `!has.x`, `need.hunger > 60`. Un choix dont les conditions
ne tiennent pas n'existe pas pour ce joueur (ni par ses mots, ni pour le modèle).

**Maître du jeu en direct** : `POST /api/admin/npcs/{id}/remote/dialogue` (rôle
modérateur) avec `yaml` (un dialogue, ajouté pour la session ou remplaçant son
homonyme) et/ou `open` + `player` (ouvrir un de ses dialogues pour ce joueur : le PNJ dit
la première réplique). Le dialogue est vérifié par l'API puis relayé par la gateway
comme un ordre (`mod_dialogue`) ; le journal de modération n'en garde que la taille.
Pour une ouverture en direct, donner un `say` au premier nœud.

**À plusieurs PNJ** : `POST /api/admin/remote-npcs/dialogue` avec `yaml` et `npcs` (liste
d'ids ; vide = tous les PNJ distants connectés). La réponse dit à qui il est parti
(`sent`, avec le résultat de chaque ordre) et qui n'était pas là (`absent`). Pour viser un
rôle ou un lieu, le dialogue le dit lui-même : `when: [role.storekeeper]`,
`when: [at.canteen]` dans `start` ; chaque client le pèse, la gateway n'en sait rien.

## 4. Où sont les dialogues

- `config/dialogues/*.yaml` (`NPC_DIALOGUES`), chargés et vérifiés au démarrage du
  client : un dialogue nommé et absent empêche de démarrer.
- Un PNJ les reçoit par sa définition (`dialogues: [canteen_menu]`) et par son esprit
  (`dialogues:` dans `config/minds/<rôle>.yaml`, donc par rôle pour les PNJ que le client garde pour ses rôles).

## 5. Reste à faire

| Sujet | Idée |
|---|---|
| Rechargement à chaud | relire `config/dialogues` sans redémarrer le client |
| MJ, suite | panneau d'admin pour écrire et envoyer (l'envoi à plusieurs PNJ existe : §3) |
| Outil d'édition | éditeur graphique d'arbres (Studio), sur ce format |
| Relations | mémoriser ce qui s'est dit avec chaque joueur (SQLite), au-delà de `once` |

## 7. Traduction à froid (12 décembre 2026)

Pour que les PNJ parlent toutes les langues du jeu **sans modèle au moment de jouer**, le studio fait
traduire un dialogue une fois, hors jeu, et l'auteur relit.

- **Format** (`src/dialogue/translate.rs`) : `translations: { en: { reviewed: false, entries: {…} } }` dans le
  fichier du dialogue, et `glossary: […]` (noms qui ne se traduisent pas : lieux, corporations). Une entrée est
  `clé → texte` (ou `mots` pour un `match`) et garde l'**empreinte du texte source** dont elle vient. Clés :
  `start.match`, `start.intent`, `style.*`, `nodes.<n>.say|llm|facts.<i>`, `…choices.<i>.match|intent`,
  `…otherwise.say|llm`. Les mots qui ouvrent une branche sont traduits avec le reste ; la logique (effets,
  conditions, liens) ne l'est pas, l'arbre est commun à toutes les langues.
- **Brouillon, puis relu** : une traduction du modèle est `reviewed: false` ; `localized(fichier, langue, drafts)`
  ne la joue que si l'auteur l'a marquée relue (ou pour l'essai du studio avec `drafts`).
- **Source modifiée = entrée périmée** : l'empreinte ne correspond plus, l'entrée n'est pas jouée (la réplique
  source l'est) et `stale()` la liste ; retraduire ne demande au modèle que ce qui manque ou est périmé.
- **Garde-fous** : chaque clé doit revenir, texte et mots de taille raisonnable, chaque mot du glossaire présent
  dans la source doit survivre dans la traduction ; sinon un nouvel essai, puis une erreur.
- **API** : `POST /api/dialogues/translate` (`{dialogue, language}`) renvoie le brouillon sans rien garder ; le
  studio le range dans `translations[langue]` et enregistre comme toute modification.
- **Mesure** (`village_guide`, 21 textes, `translate_live`) : `qwen3.5-9b` 24 s, `qwen3-4b` 6 à 8 s ; les deux
  donnent un brouillon lisible en anglais et en espagnol, y compris les mots-clés (« quoi faire » → « what to
  do » / « qué hacer »). Le 9B a laissé « what's up » pour « quoi faire » : relire reste nécessaire. Pour un
  gros arbre, le 9B se justifie : personne n'attend en jeu.
- **Studio** : onglet « Traductions » d'un dialogue (`studio/src/dialogue/Translate.tsx`) : glossaire, traduire dans une
  langue, relire en face de la source, corriger, marquer relue, retraduire ce qui est périmé
  (`POST /api/dialogues/translations` donne les lignes à relire).
- **Pas fait** : le choix de la langue au moment de jouer (attend la langue envoyée par le client Godot ;
  `localized` est prêt), une liste `languages` qui
  limite un personnage à quelques langues, la traduction du lore.

### Jouée selon la langue du joueur (13 décembre 2026)

Le client du jeu envoie la langue du joueur avec chaque phrase (`conversation_lang`, « fr », « en »…).
Au chargement, un dialogue garde une variante par traduction **relue** (`reviewed`) : mêmes nœuds, textes et
mots de `match` traduits. Quand un joueur parle, le PNJ joue la variante de sa langue ; sans traduction relue
dans cette langue (ou sans langue envoyée), il joue le texte tel qu'il est écrit. Un brouillon n'est jamais
joué. La langue est choisie à chaque phrase : un joueur qui change de langue au milieu d'un arbre continue
au même nœud, dans la nouvelle langue. Les `barks` sont traduits de la même façon.
