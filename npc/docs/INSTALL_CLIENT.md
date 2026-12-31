# Studio PNJ : faire vivre vos PNJ dans DyingStar

Ce programme (`npc-client`) fait vivre vos PNJ depuis votre ordinateur : leur caractère,
leurs envies, leurs dialogues, leur façon de parler. Il se règle dans votre navigateur.

## 1. Lancer

1. Décompressez l'archive où vous voulez (gardez le dossier `config` à côté du programme).
2. Lancez `npc-client` (`npc-client.exe` sous Windows) par un double-clic.
   - **macOS** : la première fois, clic droit › Ouvrir (programme non signé).
   - **Windows** : si SmartScreen s'affiche, « Informations complémentaires » › « Exécuter quand même ».
   - **Linux** : `./npc-client` dans un terminal ouvert dans le dossier.
3. Votre navigateur s'ouvre sur le Studio (`http://localhost:9500`). Sinon, ouvrez cette
   adresse vous-même.

## 2. Première connexion

Le Studio demande :

- **l'adresse du jeu** (elle se termine par `/gateway/control`). En `https://…`, le client
  passe en **WebTransport** (UDP, comme le jeu : le plus rapide) ; en `wss://…` ou `ws://…`,
  en WebSocket. En développement local, avec le cluster k3d :
  `https://npc.dyingstar.local:30102/gateway/control`, avec « Accepter un certificat non
  vérifié » (sous Avancé : le certificat de dev est auto-signé), ou à défaut
  `ws://npc.dyingstar.local/gateway/control`. `npc.dyingstar.local` doit pointer sur
  `127.0.0.1` (`/etc/hosts`, que `start-dev` remplit) ;
- **votre clé de PNJ** (elle commence par `npcgw_`), que vous donne le jeu. Un
  administrateur la crée dans l'interface d'administration, **PNJ › Jetons** (elle n'y est
  montrée qu'une fois).

Le Studio vérifie qu'elles fonctionnent. Avec **« Se souvenir »** (coché par défaut), il les
garde dans le fichier `npc-client.env`, à côté du programme : les fois suivantes, il démarre
directement. Sans, il les redemande à chaque lancement. **Ne partagez pas ce fichier** : il
contient votre clé.

Pour changer de jeu ou de clé : **« Changer de jeu ou de clé… »** en bas du menu du Studio. Le
client oublie ce qu'il gardait et s'arrête ; relancez-le.

## 3. Dans le Studio

- **Mes PNJ** : (recherche et filtres en haut, « Dupliquer… » sur chaque carte) chacun de vos PNJ est un personnage, en direct : ce qu'il fait et ce dont
  il a envie. Créez-en un (un modèle et son nom en jeu, unique), ouvrez-le pour le
  modifier (sa voix, sa journée, son comportement avec un banc d'essai, ses dialogues sur
  un canevas), mettez-le en pause, donnez-le à un autre joueur (un fichier valable
  15 minutes), recevez-en, supprimez-le (le PNJ et son personnage).
- **Modèles** : des personnages tout prêts à reprendre, livrés ou les vôtres ; ils se
  modifient directement.
- **Réglages** : le modèle de langage avec lequel vos PNJ parlent. Activez-le, choisissez
  le serveur (boutons LM Studio, Ollama, ou une adresse en ligne avec sa clé), « Tester la
  connexion » propose ses modèles. Enregistré, il sert tout de suite. Ces réglages passent
  avant les variables `LLM_*` ; un champ vide reprend la leur. La clé reste sur votre
  ordinateur et n'est jamais réaffichée.

Tout ce que vous écrivez est gardé dans le programme, avec ses versions (vous pouvez
revenir en arrière). Les modèles fournis se modifient librement.

## 4. Pour aller plus loin

| Réglage (dans `npc-client.env` ou l'environnement) | Effet |
|---|---|
| `LLM_ENABLED=true`, `LLM_BASE_URL`, `LLM_MODEL` | vos PNJ parlent avec un modèle de langage (local : LM Studio, Ollama) |
| `LLM_PROVIDERS` | d'autres serveurs de modèles (OpenRouter, Groq…), choisis PNJ par PNJ |
| `NPC_CLIENT_API_BIND` | l'adresse du Studio (`127.0.0.1:9500` ; `off` : pas de Studio) |
| `NPC_OPEN_BROWSER=0` | ne pas ouvrir le navigateur au lancement |

**Votre assistant IA** (Claude, Cursor…) peut gérer vos PNJ et écrire leurs dialogues :
ajoutez le serveur MCP `http://127.0.0.1:9500/mcp`, ou la commande `npc-client mcp`.

L'API du Studio est décrite dans `client-openapi.yaml`.

## 5. Quel modèle de langage choisir

Mesuré sur le banc du projet (64 cas : outils, lore, pièges, fuites, injections, ton, actions, langues, paiement ;
`docs/NPC_LORE.md`), en local avec LM Studio, quantification Q4_K_M, taille déclarée `small` :

| Modèle | Réussite au banc | Réponse typique | Mémoire | À savoir |
|---|---|---|---|---|
| `qwen/qwen3-4b` | **le meilleur** (environ 87 à 93 %) | 0,35 s | 2,5 Go | choix conseillé ; bon sur les ordres (« suis-moi », « va au puits ») et les langues |
| `google/gemma-4-e2b` | environ 84 % | 0,55 s | 4,4 Go | n'invente jamais et ne donne jamais d'argent à tort, mais ignore souvent un ordre |
| `qwen/qwen3.5-9b` | équivalent au 4B | 1,2 s | 6,5 Go | pas mieux, 3 fois plus lent : à réserver à la traduction des dialogues |
| `google/gemma-4-e4b` | mauvais en choix libre (44 %), correct avec `llm.menu` (77 %) | 1 à 2 s | 6,3 Go | pas recommandé |

Pour tout PNJ : déclarez la taille du modèle (`small` pour un 4 B) dans les Réglages, ou `LLM_MODEL_TIER=small`. Le
**lore** est ce qui rapporte le plus (environ +20 points) : un modèle de 4 B qui connaît le lore bat un modèle
plus gros qui ne le connaît pas. Un modèle plus lent n'est pas meilleur ici. Les chiffres sont ceux d'un banc
précis ; refaites-le (`cargo test llm_live_eval -- --ignored`) avant de changer de modèle.
