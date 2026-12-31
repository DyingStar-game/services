# Studio PNJ

La page du client PNJ (`npc-client`) : ce que son propriétaire voit et décide de ses
PNJ, dans son navigateur, sur `http://127.0.0.1:9500` (l'adresse de l'API du client,
`NPC_CLIENT_API_BIND`). Pensée pour des joueurs qui n'écrivent pas de YAML : modèles à
reprendre, formulaires guidés, messages en langage courant, réglages avancés repliés.

- **Mes PNJ** : **un personnage = un PNJ**. En direct (ce que chacun fait, son envie du
  moment) ; « Nouveau PNJ » = un modèle (ou rien) et son nom en jeu, unique parmi les
  personnages et PNJ du client, fixé à la création ; mettre en pause, donner à un autre
  joueur (fichier), recevoir ; supprimer (en tapant son nom) retire le PNJ du jeu et efface
  son personnage. Les PNJ sans personnage (reçus, rôles) y sont aussi.
- **Un personnage** (`#/characters/<clé>`) : une définition avec **sa propre copie**
  d'esprit et ses dialogues, édités ensemble (sa voix, sa journée, son comportement avec
  le banc d'essai, ses dialogues sur leur canevas, dans l'onglet). Un esprit partagé
  (celui d'un rôle) devient sa copie au premier enregistrement.
- **Un PNJ** (`#/npcs/<id>`) : ce qu'il fait, ses journaux, ses tâches.
- **Modèles** : des personnages tout prêts (livrés : un par définition fournie, avec son
  esprit et ses dialogues ; ou les vôtres : « Enregistrer comme modèle »), modifiables
  directement (`#/templates/<nom>` ; un modèle livré enregistré devient votre version).
- **Rôles** (seulement sur un client qui joue des rôles, celui du cluster) : les
  comportements des villageois et magasiniers. Ailleurs, rien n'est partagé : l'esprit et
  les dialogues d'un personnage ne se voient que dans ce personnage.
- **Traductions** (onglet d'un dialogue) : le modèle des Réglages traduit le dialogue hors jeu, mots-clés compris
  (`POST /api/dialogues/translate`) ; l'auteur relit chaque texte en face de sa source, le corrige, puis marque la
  langue comme relue : seulement alors elle est jouée. Un texte dont la source a changé est « à retraduire ».
- **Voir le prompt envoyé** (essai « Parler au personnage ») : le message système et le message utilisateur que
  son modèle recevrait pour la phrase en cours, avec le lore trouvé et la version du prompt ; rien n'est envoyé.
- **Mesurer la vitesse** (Réglages) : deux courtes requêtes avec le modèle en place (`POST /api/settings/llm/speed`), le
  temps d'une réplique, les jetons par seconde et un verdict en mots de conversation (fluide / correct / trop lent).
- **Rejouer le banc de test** (essai « Parler au personnage ») : fait répondre le modèle en place, avec la personnalité
  à l'écran, à des cas livrés (manipulations, ton d'assistant, confidences, dons) et à vos phrases (ce que la réponse doit
  contenir, ne doit jamais contenir) ; `POST /api/characters/bench`, 40 cas au plus, rien n'est gardé.
- Partout : versions (comparer, rétablir), l'adresse suit l'écran
  (`#/characters/maija_walter`), quitter sans enregistrer demande d'abord.

Les comportements sont gardés **dans le client** (SQLite), versionnés : pas besoin de
git. Les fichiers livrés (`config/dialogues`, `config/minds`, `config/client`) sont des
modèles ; la version du joueur du même nom les remplace, la supprimer les rétablit.

## Développer

    npm ci
    npm run dev     # page sur http://localhost:5173, API d'un npc-client lancé (127.0.0.1:9500)
    npm test        # modèles, et l'application montée avec une API simulée (src/test/)
    npm run api     # src/api.gen.ts depuis ../client-openapi.yaml, après l'avoir changé
    npm run build   # vérifie api.gen.ts, puis dist/, embarqué par le prochain `cargo build`

Repères :

- **API** : les types viennent du contrat (`src/api.gen.ts`, généré) ; `src/api.ts` les
  nomme et appelle le client. Changer une réponse = changer `client-openapi.yaml`, puis
  `npm run api`.
- **Textes** : par clé stable (`t('hub.newNpc')`), mots dans `src/locales/fr.ts` et
  `en.ts` (le compilateur exige chaque clé en anglais ; un test refuse les clés
  inutilisées et vérifie les `{variables}`). Changer les mots, jamais la clé.
- **Écrans** : `src/router.ts` (l'adresse), `src/ui/` (fenêtres de confirmation,
  onglets, messages, versions) : pas de `confirm`/`prompt`/`alert` du navigateur.

Pile : React, TypeScript, React Flow (`@xyflow/react`), Vite. L'API est décrite dans
`../client-openapi.yaml`.
