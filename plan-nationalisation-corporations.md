# Plan — Entreprises nationalisées d'une entité politique + financement par subventions

> Document de planification à implémenter (Social + Economie).
> Décisions validées : statut `ownership` sur la corporation, subvention à la demande
> (pas de table de budgets), permission politique dédiée `manage_corporations`.

## 1. Contexte et état des lieux

**Ce qui existe déjà**

- `corporations.politicalEntityId` (Social, `social/src/db/schema/corporations.ts:56`) = **siège fiscal**, détachable librement par le CEO via `PUT /api/corporations/:id/politics` (permission `manage_corporation`). Miroir Economie : `corporation_settings.politicalEntityId` (`economie/src/db/schema/corporations.ts:46`).
- Aucun endpoint listant les corporations d'une entité politique.
- Trésorerie politique complète dans Economie : wallet, taxes, mint, `credit`/`debit` internes (`economie/src/routes/internal.routes.ts:363-506`), fonction atomique `transfer()` (`economie/src/services/transactions.service.ts:158`).
- Autorisations déléguées à Social : `POST /api/internal/authorize` via `authorizeAction()` (`economie/src/services/social.client.ts:138`), pattern `requireTreasuryPermission` (`economie/src/services/corporations.service.ts:108`), action cross-service `mission:treasury:commit` (`social/src/services/permissionCatalog.ts:157`).
- Types de transactions (`economie/src/db/schema/transactions.ts:19`) : pas de `subsidy`, pas de concept « budget » nulle part dans le projet.

**Décisions validées**

1. Nationalisation = **statut sur la corporation** (`ownership` + date), le siège fiscal existant reste tel quel.
2. Financement = **subvention à la demande** (virement atomique trésor politique → trésor corporation), pas de table de budgets.
3. Droit de nationaliser = **permission politique dédiée** `manage_corporations` sur les offices.

**Condition de financement** : la corporation doit être **rattachée à l'entité (siège fiscal) ET `state_owned`**. La nationalisation force le siège fiscal (seulement si `null`) ; la dé-nationalisation n'y touche pas.

---

## 2. Volet A — Social (statut, liste, permission)

### A1. Schema + migration

- `social/src/db/schema/corporations.ts` :
  - Ajouter `export const CORPORATION_OWNERSHIP = ['private', 'state_owned'] as const;` + type `CorporationOwnership`.
  - Colonnes sur `corporations` :
    - `ownership: text('ownership').$type<CorporationOwnership>().notNull().default('private')`
    - `stateOwnedAt: timestamp('state_owned_at', { withTimezone: true })`
- `social/src/db/schema/politics.ts` :
  - Ajouter `'manage_corporations'` à `POLITICAL_PERMISSIONS` (ligne 46) avec commentaire : « Attach, nationalize and detach the corporations of the entity. » — le head office reçoit tout `[...POLITICAL_PERMISSIONS]` automatiquement (`politics.service.ts:100`).
- Générer la migration : `pnpm db:generate` dans `social/` → `drizzle/0002_*.sql` (0000 et 0001 existent).

### A2. Services

- `social/src/services/corporations.service.ts` :
  - `listCorporationsForPoliticalEntity(entityId, limit, offset): Promise<Page<CorporationSummary>>` — `WHERE political_entity_id = ?`, tri `asc(name)`, pagination `page()` (pattern `listSubsidiaries`), via l'index existant `corporations_political_entity_idx`.
  - Exposer `ownership` dans les réponses de corporation (summary/page).
- `social/src/services/politics.service.ts` :
  - `setCorporationOwnership(entityId, actorId, corporationId, ownership)` :
    - permission politique **`manage_corporations`** via le mécanisme `requirePoliticalPermission` existant ;
    - `state_owned` :
      - `corporation.politicalEntityId === null` → forcer `politicalEntityId = entityId` ;
      - `corporation.politicalEntityId !== entityId` → `409 CORPORATION_NOT_ATTACHED` ;
      - `stateOwnedAt = now` ;
    - `private` → `stateOwnedAt = null` (siège fiscal inchangé) ;
    - écrire `recordCorporationActivity(..., 'nationalized' | 'denationalized', {...})` et `recordPoliticalActivity(...)`.
  - Étendre `PoliticalEntityPage` (ligne 422) : `corporations: CorporationSummary[]` + `corporationCount: number`, constante `PAGE_CORPORATIONS = 20`, peuplé dans `getPoliticalEntityPage` (ligne 446) via `Promise.all`.

### A3. Routes (`social/src/routes`)

- `politics.routes.ts` :
  - `GET /:entityId/corporations` (params + `limitQuery`) → `listCorporationsForPoliticalEntity`, après `requirePoliticalEntity` — miroir de `/children` (ligne 87).
  - `PUT /:entityId/corporations/:corporationId/ownership` → `setCorporationOwnership`.
- `schemas.ts` :
  - `corporationOwnershipParams` (entityId + corporationId, pattern `politicalOfficeParams` ligne 296) ;
  - `corporationOwnershipBody` (`z.object({ ownership: z.enum(CORPORATION_OWNERSHIP) })`).

### A4. Catalogue de permissions (`social/src/services/permissionCatalog.ts`)

- Entrée legacy `{ action: 'manage_corporations', holder: 'political', legacy: true }` (description FR/EN : rattacher/nationaliser les corporations de l'entité).
- Entrée cross-service `{ action: 'economie:subsidy:grant', holder: 'political', legacy: false, satisfiedBy: ['manage_treasury'] }` (description : « Grant a subsidy from the political treasury to a state-owned corporation » / « Accorder une subvention du trésor politique à une corporation nationalisée »).

### A5. Endpoint interne étendu (`social/src/routes/internal.routes.ts:313`)

- `GET /corporations/:corporationId/politics` : ajouter `ownership` et `stateOwnedAt` à la réponse (source de vérité pour Economie).

---

## 3. Volet B — Economie (subventions)

### B1. Type de transaction (`economie/src/db/schema/transactions.ts`)

- Ajouter `'subsidy'` à `TRANSACTION_TYPES` (ligne 19). **Pas de migration SQL** : la colonne est `text` sans CHECK.

### B2. Service — nouveau `economie/src/services/subsidies.service.ts`

`grantSubsidy({ entityId, corporationId, actorId, amount, currency = 'credits', memo? })` :

1. `amount > 0` sinon `400 INVALID_AMOUNT`.
2. Autorisation : `authorizeAction({ holderType: 'political', holderId: entityId, playerId: actorId, action: 'economie:subsidy:grant' })` (via `social.client.ts`) — mapping des refus en `403` (pattern `requireTreasuryPermission`, y compris repli `authDevBypass`).
3. Éligibilité : appel `GET {social.apiUrl}/api/internal/corporations/:corporationId/politics` (nouvelle fonction `getCorporationPoliticalAttachment` dans `economie/src/services/social.client.ts`) :
   - `politicalEntityId !== entityId` → `409 CORPORATION_NOT_ATTACHED` ;
   - `ownership !== 'state_owned'` → `403 NOT_STATE_OWNED`.
4. `ensurePoliticalAccount(entityId, currency)` + `ensureCorporationAccount(corporationId, currency)`, puis **un seul** appel `transfer({ fromAccountId, toAccountId, amount, type: 'subsidy', reference: 'political_subsidy', details: { entityId, corporationId, memo } })` — atomique, solde insuffisant → `409 INSUFFICIENT_FUNDS`.
5. Retourner la ligne de transaction + nouveau solde.

### B3. Route joueur — nouveau `economie/src/routes/politics.routes.ts`

- Montage dans `economie/src/routes/index.ts` : `apiRouter.use('/politics', playerAuth, politicsRoutes);`.
- `POST /:entityId/corporations/:corporationId/subsidies` — `subsidyBody` (zod) → `grantSubsidy`.
- `GET /:entityId/subsidies?limit=&offset=` — ledger du compte politique filtré `type = 'subsidy'` (via `listPoliticalTransactions` + filtre, ou nouvelle fonction).
- `economie/src/routes/schemas.ts` :
  - `subsidyBody` (`amount: z.number().int().positive()`, `currency?`, `memo?`) ;
  - `politicalCorporationParams` (entityId + corporationId).
- i18n : messages FR/EN dans `economie/src/i18n/messages.ts` (erreurs `subsidy.*`).

---

## 4. Volet C — Docs, tests, vérifications

- **`social/openapi.yaml`** : `GET /api/politics/{entityId}/corporations`, `PUT /api/politics/{entityId}/corporations/{corporationId}/ownership`, champ `ownership` sur Corporation, réponse interne `/api/internal/corporations/{corporationId}/politics` étendue.
- **`social/Readme.md`** : ligne 183 (page politique : + corporations), ligne 142 (corporations : + ownership), permission `manage_corporations` dans la liste des permissions politiques.
- **`economie/openapi.yaml`** + **`economie/Readme.md`** : endpoints subventions, type `subsidy` dans les types de transaction.
- **Tests Social** (vitest + PGlite, pattern `social/tests/presence.test.ts`) : nouveau `social/tests/politicsCorporations.test.ts` couvrant :
  - liste des corporations d'une entité (paginée) ;
  - nationalisation happy path + `403` sans `manage_corporations` + `409` corp non rattachée ;
  - dé-nationalisation (remet `state_owned` → `private`, `stateOwnedAt` null) ;
  - page publique `GET /:entityId` contient `corporations`/`corporationCount`.
- Economie n'a pas de harness de tests → se limiter à `pnpm type-check`.
- **Commandes de vérification** : `pnpm type-check` (social + economie), `pnpm test` (social), `pnpm db:generate` (social, sans ré-générer si à jour).
- **PR** : blocs `CHANGELOG_EN` / `CHANGELOG_FR` selon le skill `changelog-entry` (check « Check Changelog Entry »).

---

## 5. Points d'attention pour l'implémentation

1. **Miroir Economie déjà désynchronisé** : quand le CEO change le siège fiscal via Social, `corporation_settings.politicalEntityId` n'est pas mis à jour (Social n'appelle pas `PUT /api/internal/corporations/:id/affiliation`). Le plan en fait foi via Social (appel interne) pour la subvention — ne pas utiliser le miroir local pour ce contrôle. Divergence pré-existante à signaler dans la PR (elle peut fausser l'assiette `corporateTaxBps`), hors périmètre de fix.
2. Ne pas dupliquer de logique de permission : tout passe par `permissionCatalog.ts` + `authorize.service` (règle du fichier : « nothing outside this file may hardcode a permission name »).
3. La migration Social est `0002` (0000/0001 existent) ; ne pas écraser les migrations existantes.
4. `corporations` n'a pas d'index sur `ownership` — inutile pour l'échelle actuelle, le listing filtre d'abord par `politicalEntityId` (indexé).
5. Ordre d'implémentation conseillé : A1 → A4 → A5 → A2 → A3 → B1 → B2 → B3 → C (chaque étape type-checkable).
