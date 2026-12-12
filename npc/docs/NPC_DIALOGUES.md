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
  **Piste** (non commencée) : le studio traduit les dialogues à froid (brouillon à relire, mots `match`
  compris, empreinte du source pour repérer une traduction périmée) pour que les PNJ parlent toutes les
  langues du jeu ; `languages` limiterait un personnage à quelques-unes.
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
    effects: { has.repas_servi: true }
    end: true
```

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
son terme). Syntaxe : `has.x`, `!has.x`, `need.hunger > 60`. Un choix dont les conditions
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
