# Service law

Les **lois** des pouvoirs du jeu, les **infractions** des joueurs et leurs **conséquences**.

Une loi n'empêche jamais un geste : elle lui donne un coût. Le service ne connaît aucun pouvoir par son
nom : ARES n'est qu'un identifiant, comme le sera un pouvoir tenu par des joueurs.

Même pile et mêmes conventions que [`mission`](../mission/). Contrat HTTP : [`openapi.yaml`](./openapi.yaml).

## Comment ça marche

1. Le simulateur dit quel pouvoir gouverne quel lieu (`PUT /api/internal/jurisdictions/{placeId}`).
2. Un narrateur écrit une loi (`POST /api/admin/laws`) : l'acte visé, qui peut le constater, le délai
   laissé pour réparer, les sanctions, le texte en français et en anglais.
3. Le jeu signale un **fait** (`POST /api/internal/offences`). C'est le service qui dit si c'est une
   infraction. Sinon il répond pourquoi : `no_jurisdiction`, `no_law`, ou `tolerated` (la loi existe, mais
   ce témoin ne peut pas la constater).
4. S'il y a un délai, le joueur est averti. Le jeu signale qu'il est parti
   (`POST /api/internal/offences/cleared`) : l'infraction est abandonnée.
5. Le délai passé, l'amende est prélevée et versée au pouvoir. Ce qui ne peut pas être payé est perdu en
   réputation (domaine `divers`).

## Règles tenues par le code

- **Jamais rétroactif** : une loi ne commence pas dans le passé, et un fait est jugé par la loi en vigueur
  quand il a eu lieu. L'infraction garde une copie des sanctions.
- **Rien ne s'efface** : modifier une loi crée une version, l'abroger la termine.
- **Une loi propre à un lieu passe avant** celle de tout le pouvoir.
- **Jamais payé deux fois** : chaque mouvement porte une clé, et le montant est écrit avant le débit.
- **Réputation** : `social` n'a pas de clé contre les doublons. L'infraction est donc close *avant* le
  retrait : une panne à cet instant fait perdre la sanction, jamais la doubler.
- **Plafond** par infraction (`LAW_MAX_FINE`) et arrêt général (`LAW_SETTLE_INTERVAL_SECONDS=0`).

Ajouter un acte ou une sanction (la prison, par exemple) : `src/kinds.ts`.

## Lancer et tester

```bash
cp .env.example .env
docker compose -f docker/docker-compose.yml --env-file .env up   # API + postgres
pnpm test                                                        # base en mémoire
TEST_DATABASE_URL=postgres://… pnpm test                         # vraie base JETABLE : elle est vidée
```

## Droits Keycloak

| Qui | Rôle |
|---|---|
| Le jeu | `law:report` (signaler), `law:read` |
| Le simulateur | `law:jurisdiction:write`, `law:report` |
| Les narrateurs | `law-editor` (les `admin` et `supervisor` l'ont d'office) |
| `svc-law`, ce service | `economie:wallet:read`, `economie:wallet:debit`, `economie:politics:manage`, `social:standing:write`, `social:notify:write` |
