# Studio PNJ

La page du client PNJ (`npc-client`) : ce que son propriétaire voit et décide de ses
PNJ, dans son navigateur, sur `http://127.0.0.1:9500` (l'adresse de l'API du client,
`NPC_CLIENT_API_BIND`). Pensée pour des joueurs qui n'écrivent pas de YAML : modèles à
reprendre, formulaires guidés, messages en langage courant, réglages avancés repliés.

- **Mes PNJ** : en direct (ce que chacun fait, son envie du moment), créer, mettre en
  pause, donner à un autre joueur (fichier), recevoir, supprimer.
- **Dialogues** : modèles livrés et dialogues du joueur ; éditeur en canevas (une carte
  par réplique, une flèche par réponse du joueur), essai sans lancer le jeu, versions
  (rétablir), import et export YAML.

Les comportements sont gardés **dans le client** (SQLite), versionnés : pas besoin de
git. Les fichiers livrés (`config/dialogues`, `config/minds`, `config/client`) sont des
modèles ; la version du joueur du même nom les remplace, la supprimer les rétablit.

## Développer

    npm ci
    npm run dev     # page sur http://localhost:5173, API d'un npc-client lancé (127.0.0.1:9500)
    npm test        # modèle d'un dialogue, et l'application montée avec une API simulée
    npm run build   # dist/, embarqué par le prochain `cargo build` de npc-client

Pile : React, TypeScript, React Flow (`@xyflow/react`), Vite. L'API est décrite dans
`../client-openapi.yaml`.
