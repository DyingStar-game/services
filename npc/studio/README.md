# Studio PNJ

La page du client PNJ (`npc-client`) : ce que son propriétaire voit et décide de ses
PNJ, dans son navigateur, sur `http://127.0.0.1:9500` (l'adresse de l'API du client,
`NPC_CLIENT_API_BIND`). Pensée pour des joueurs qui n'écrivent pas de YAML : modèles à
reprendre, formulaires guidés, messages en langage courant, réglages avancés repliés.

- **Mes PNJ** : en direct (ce que chacun fait, son envie du moment), créer, mettre en
  pause, donner à un autre joueur (fichier), recevoir, supprimer (en tapant son nom).
- **Un PNJ** : ce qu'il fait, ses journaux, ses tâches (en donner, en annuler).
- **Définitions**, **Esprits** : formulaires guidés, banc d'essai pour un esprit.
- **Dialogues** : modèles livrés et dialogues du joueur ; éditeur en canevas (une carte
  par réplique, une flèche par réponse du joueur), essai sans lancer le jeu, import et
  export YAML.
- Partout : versions (comparer, rétablir), l'adresse suit l'écran (`#/minds/villager`),
  quitter sans enregistrer demande d'abord.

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
