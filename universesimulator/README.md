# universesimulator

Simulates the physical economy of the universe: stocks of water, food and ores in the
warehouses of villages and cities, their production and consumption, the supply missions
that move goods hop by hop, mining missions, prices driven by distance and by supply and
demand, and the federation treasury that pays the missions.

The service **orchestrates** the existing game services (see [ADR 0003](docs/adr/0003-orchestrator-of-existing-services.md)):

| Concern | Owner |
|---|---|
| Political hierarchy (commune → agglomeration → … → federation) | social |
| Stocks (holder type `warehouse`, id = cargo_depot UUID) | inventory |
| Villages (`poi_village`) and warehouses (`cargo_depot`, linked by `poi_uuid`) | persistence |
| Missions (escrowed on the federation treasury) | mission |
| Treasury and money issuance | economie |
| Route graph, village policies and flows, warehouse capacities, mineral sources, supply orders, prices, tick | **universesimulator** (PostgreSQL) |

The first entity governing supply, **ARES**, a corporation (its `kind`, ADR 0016; the table and the routes
say `federations` for all of them), governs planet `tarsis_3` (SandBox). Decisions are recorded in
[`docs/adr`](docs/adr/README.md).

## Villages and warehouses (ADR 0013)

A **village** is a persistence `poi_village` (e.g. `M0002`, `F0011`) and a commune in social.
Its **warehouses** are the `cargo_depot` objects whose object_data field **`poi_uuid`** holds the
village's UUID; `mining_depot` objects are ignored. The stock of a village is the sum of its
warehouses. Thresholds, flows, routes and mineral sources are per village; capacities per
warehouse. Deliveries and production go to the village's main warehouse.

## How it works

Every `SIM_TICK_SECONDS` (one replica at a time, PostgreSQL advisory lock), per federation:

1. read the warehouse stocks from inventory (and, periodically, refresh the political cache and
   attach newly linked cargo_depots);
2. apply village flows (`ratePerHour × elapsed game hours`): production to the main warehouse,
   consumption from the most stocked warehouses;
3. reconcile published missions: a completed transport leg consumes its inventory hold into
   the next warehouse and starts the next leg; a cancelled/expired mission is republished, up
   to `SIM_LEG_MAX_ATTEMPTS`;
4. recompute prices: federation index from supply and demand, local buy/sell prices;
5. plan: a village below its `minThreshold` gets a **mining order** when it has a mineral
   source, otherwise a **transport order** from the nearest village with a surplus
   (Dijkstra on the route graph), split into one **leg per hop**; without any surplus, mining
   is ordered in the nearest village holding a source;
6. publish pending legs: inventory hold on the origin, reward priced from distance, cargo value
   and urgency, mission created in the mission service, issued and **escrowed by the
   federation** (`scriptId = usim:leg:<leg>:<attempt>`). Before that, a mission nobody has taken
   whose reward is more than 10 % away from its current price is cancelled and published again
   (inspections: any difference; ADR 0021);
7. treasury: mint `mintBatch` when an escrow was refused or the treasury is below its floor;
8. snapshot stocks into the history.

## API

Contract: [`openapi.yaml`](openapi.yaml) (also served at `GET /openapi.yaml`).

| Prefix | Auth | Content |
|---|---|---|
| `/healthz` | none | health |
| `/api/*` | player token | federations, entities, resources, prices, villages (aggregated stocks, warehouses), warehouses (live stocks), entity stock, paths, orders |
| `/api/internal/*` | service account, `aud=universesimulator-api` | same reads (`usim:read`), `GET /warehouses/by-poi/{uuid}`, `POST /warehouse-deliveries`, `POST /warehouse-sales`, `PUT /machines`, `PUT /breakdowns/{id}/repaired` and `PUT /damages` (`usim:deliver`), `POST /orders` (`usim:write`) |
| `/api/admin/*` | moderation role (writes: `admin`/`supervisor`) | dashboard, network, histories, local prices, configuration (villages, village policies, flows, warehouse capacities, routes, mineral sources), orders (`POST /orders/preview`: the way and the pay of one, without making it), simulation control, `POST /import` |

### Off-mission deliveries (game server)

```http
POST /api/internal/warehouse-deliveries
{ "idempotencyKey": "drop-…", "warehouse": { "poiUuid": "…" }, "resource": { "code": "ore.gold" },
  "quantity": 500, "deliverer": { "type": "player", "id": "…" } }
→ 201 { "acceptedQuantity": 500, "rejectedQuantity": 0, "stock": 1500, "delivery": { … } }
```

The accepted quantity (capped by the warehouse capacity) is transferred from the player to the
warehouse in inventory. No payment (ADR 0012). Replays with the same key return `200`.

### Off-mission sales (game server, ADR 0017)

```http
POST /api/internal/warehouse-sales
{ "idempotencyKey": "drop-…:sale", "warehouseId": "…", "goodType": "ore.gold", "quantity": 120, "playerId": "…" }
→ 201 { "quantity": 120, "unitPrice": 30.0, "amount": 3600, "currency": "credits", "paid": true, "sale": { … } }
```

What a player shelved that no mission of theirs counted is bought at the market price, from the treasury.
The sale is recorded before it is paid: a replay with the same key returns `200` and pays what was left to
pay; the same key for another sale returns `409 IDEMPOTENCY_CONFLICT`.

### Damaged objects (game server, ADR 0022)

```http
PUT /api/internal/damages
{ "scene": "tarsis_3",
  "damages": [{ "id": "…", "kind": "crate", "position": { "x": 0, "y": 0, "z": 0 }, "health": 0.42,
                "culprit": "…", "vehicle": false, "inUse": false }],
  "repaired": [{ "id": "…", "playerId": "…", "holderId": null }],
  "gone": ["…"] }
→ 200 { "known": 1, "open": [{ "objectId": "…", "damageId": "…", "missionId": "…" }] }
```

What Charpy damaged under 60 % is offered for repair by the federation's infrastructure division, from the
nearest village. The culprit pays back what the repair cost (a reward, or the compensation of a holder
beaten to the repair); what they cannot pay is taken from their `divers` standing.

## Service roles

Inbound: `usim:read`, `usim:write`, `usim:deliver` (realm roles, audience `universesimulator-api`).
`svc-game` needs `usim:read` and `usim:deliver`.

Outbound, client `svc-universesimulator` (client credentials) needs:

| Service (audience) | Roles |
|---|---|
| mission (`mission-api`) | `mission:read`, `mission:write`, `mission:escrow:politics` |
| inventory (`inventory-api`) | `inventory:read`, `inventory:hold`, `inventory:transfer`, `inventory:credit` |
| social (`social-api`) | `social:politics:read`, `social:politics:write`, `social:notify:write`, `social:standing:write` |
| economie (`economie-api`) | `economie:wallet:ensure`, `economie:wallet:read`, `economie:wallet:credit`, `economie:wallet:debit`, `economie:politics:read`, `economie:politics:manage`, `economie:money:issue` |

and must be listed in `INTERNAL_SERVICE_CLIENTS` of these four services.

## Local development

```bash
cp .env.example .env          # EXTERNAL_MODE=dry_run: no other service needed
make db-up                    # PostgreSQL 17 on localhost:5434
cargo run
make import-seed              # ARES world on tarsis_3 (seeds/tarsis_3-ares.json)
make tick                     # force a tick
```

`EXTERNAL_MODE=dry_run` replaces social, inventory, mission, economie and persistence with an
in-memory stand-in (state is lost on restart). Use `EXTERNAL_MODE=live` with the service URLs and
`SERVICE_CLIENT_SECRET` (or `OUTBOUND_INTERNAL_API_KEY` with the services' dev bypass) to run
against the real services.

The planet is found in the world by its name (`planetInternalName`, the scene `tarsis_3`): each
environment gives it its own uuid, so the seed names none. A `planetPoiUuid` in a world file is only
tried when the world holds no such planet.

`federation.offices` gives each level of political entity the titles of its power (ARES: a « directeur de site » at the
head of a village); a level left out keeps `social`'s usual ones, and offices changed by hand are never touched.
`federation.npcOnly` keeps them, and its companies, for NPCs (ARES); a power without it is open to players.
`federation.citizenOffices` names those of a village that its citizens hold (« Second », « Greffier »), and
`federation.population` proposes settings of the population: what somebody has set since stays.

The crowd's money (`crowd_economy`, `GET /api/admin/population/economy`) is in observation: no `economie` account moves.
Its books balance to the credit: `powers[].unaccounted` is 0, what a power pays out is back, abroad or with its people.

`seeds/tarsis_3-ares.json` imports every village of SandBox that has a
cargo_depot attached through `poi_uuid`, with profiles per village type (`mining`, `factory`)
scaled by population (profile chosen by the village `type`, else by its name prefix: `M` →
mining, `F` → factory). The import report lists the depots without `poi_uuid`. The import is
kept and replayed by the tick (every 15 min and on each forced tick): a village newly linked
to a cargo_depot appears without a new import.

## Operator commands

Inside the pod, cluster access replaces the admin token of the HTTP routes (useful with an
SSO-only account):

```bash
kubectl -n <namespace> exec deploy/service-universesimulator -- ./universesimulator import seeds/tarsis_3-ares.json
kubectl -n <namespace> exec deploy/service-universesimulator -- ./universesimulator tick
```

`import` imports the world file, keeps it for the tick replay and prints the import report;
`tick` runs a forced tick and prints its report. Both use the pod's configuration (database,
service account) and exit.

### An environment whose seed changed

The federation's own settings (`legBaseReward`, `freightRatePerTkm`, `treasuryFloor`, `mintBatch`...)
and the resources are written over by every import. But the tick replays the world file the database
kept at the last import, not the one of the image: a new image alone changes nothing. Import the seed
again (`import seeds/tarsis_3-ares.json` above, or `POST /api/admin/import`), then tick. A reward is
fixed when its mission is published: the missions already taken keep theirs; those nobody has taken
are cancelled and published again at the new price by the next tick, when it differs by more than
10 % (ADR 0021).

An import never changes what a village already has: its policies, flows, mineral sources and
capacities are inserted only when missing (ADR 0015). An environment imported before a change of the
seed (the economy scale, a threshold, a mission's size) keeps its old values, and its economy stays
the size it was. Seen in preprod on 2026-11-18: profiles from before `economyScale: 25`, a factory
aiming at 120 kg of ingots where the seed says 8 000, mining missions of 60 kg.

To bring it to the seed, clear the profiles of the resources concerned and bring their capacities to
the seed's scale (`capacity × economyScale`), then import and tick:

```sql
-- The profiles of the gold chain. Stocks are left alone: the crates in the world are the truth.
DELETE FROM village_policies     WHERE resource_id IN (SELECT id FROM resources WHERE code IN ('ore.gold', 'ingot.gold'));
DELETE FROM village_flows        WHERE resource_id IN (SELECT id FROM resources WHERE code IN ('ore.gold', 'ingot.gold'));
DELETE FROM mineral_sources      WHERE resource_id IN (SELECT id FROM resources WHERE code IN ('ore.gold', 'ingot.gold'));
-- The capacities are kept but rescaled (800 × 125 here, the seed's economyScale since 2026-12-09).
UPDATE warehouse_capacities SET capacity = 100000, updated_at = now()
  WHERE resource_id IN (SELECT id FROM resources WHERE code IN ('ore.gold', 'ingot.gold'));
```

Done again on 2026-12-09 (`economyScale` 25 → 125, `crateKg` 15 → 76, prices and freight divided by
five): the game's ores weigh a fifth of their real weight since 2026-12-01 instead of a 25th, so a crate
holds five times the metal it did, and the seed follows it to keep the same number of crates in the
economy and the same pay per crate (ADR 0015, amendment of 2026-12-09). The warehouses' stocks stay: the
game server packs the old, light crates of a shelf into crates of today's weight by itself.

Do not delete the `warehouse_capacities` rows: a capacity inserted again applies its initial stock
again (`initialBelowThreshold`: just under the village's threshold), on top of what the warehouse
holds. Do not leave them at their old size either: a warehouse buys no more than what fits under its
capacity, so one already fuller than an old, smaller capacity buys nothing.

The import report must count villages (`villages > 0`): with none, the profiles cleared above are not
created again (and the tick reports `WORLD_EMPTY`).

Check first that no supply order is open (`GET /api/admin/dashboard`, `openOrders`), and after the
tick that the villages are linked (`GET /api/admin/network`, `routes`): without routes the planner
finds no supplier and orders no transport, and says so only in its log.

## Tests

```bash
make db-up
make test        # DATABASE_URL=postgres://…:5434/… cargo test
```

Unit tests cover the graph, pricing, flows, planner and auth; integration tests
(`#[sqlx::test]`, one database per test) run full ticks against the in-memory services:
hop-by-hop transport, mining, retries and failure, minting, flows and shortages, prices,
HTTP auth layers and deliveries.
