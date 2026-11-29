# Studio PNJ : faire vivre vos PNJ dans DyingStar

Ce programme (`npc-client`) fait vivre vos PNJ depuis votre ordinateur : leur caractère,
leurs envies, leurs dialogues, leur façon de parler. Il se règle dans votre navigateur.

## 1. Lancer

1. Décompressez l'archive où vous voulez (gardez le dossier `config` à côté du programme).
2. Lancez `npc-client` (`npc-client.exe` sous Windows) par un double-clic.
   - **macOS** : la première fois, clic droit › Ouvrir (programme non signé).
   - **Windows** : si SmartScreen s'affiche, « Informations complémentaires » › « Exécuter quand même ».
   - **Linux** : `./npc-client run` dans un terminal ouvert dans le dossier.
3. Votre navigateur s'ouvre sur le Studio (`http://localhost:9500`). Sinon, ouvrez cette
   adresse vous-même.

## 2. Première connexion

Le Studio demande :

- **l'adresse du jeu** (elle se termine par `/gateway/control`) ;
- **votre clé de PNJ** (elle commence par `npcgw_`), que vous donne le jeu.

Le Studio vérifie qu'elles fonctionnent, puis les garde dans le fichier `npc-client.env`, à
côté du programme. **Ne partagez pas ce fichier** : il contient votre clé.

## 3. Dans le Studio

- **Mes PNJ** : vos PNJ en direct, ce qu'ils font et ce dont ils ont envie. Créez-en,
  mettez-les en pause, donnez-en à un autre joueur (un fichier valable 15 minutes),
  recevez-en.
- **Définitions** : décrivez un PNJ (son nom, sa façon de parler, son esprit, ses lieux,
  ses horaires) ; enregistrée, elle fait créer et jouer le PNJ.
- **Esprits** : ce qui fait vivre un PNJ (besoins, caractère, buts, tâches, règles), avec un
  banc d'essai qui montre ce qu'il choisit dans une situation donnée.
- **Dialogues** : les conversations que vos PNJ savent mener, sur un canevas.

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
