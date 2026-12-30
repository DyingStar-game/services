# Architecture Decision Records

This folder records the significant decisions taken on the `universesimulator` service,
using lightweight ADRs ([Michael Nygard format](https://cognitect.com/blog/2011/11/15/documenting-architecture-decisions)),
with the same conventions as the admin panel (`adminpanel/docs/adr`).

## Conventions

- One file per decision: `NNNN-short-title-in-kebab-case.md` (4-digit sequence, never reused).
- Start from [`template.md`](./template.md).
- Statuses: `Proposed` → `Accepted` | `Rejected`; later `Deprecated` or `Superseded by NNNN`.
- An accepted ADR is not rewritten: write a new ADR that supersedes it.
- An accepted ADR is binding. Reread the ADRs of an area before working in it.
- Written in English, like the rest of the contributor documentation.

## Index

| # | Title | Status | Date |
|---|-------|--------|------|
| [0001](./0001-record-architecture-decisions.md) | Record architecture decisions | Proposed | 2026-10-11 |
| [0002](./0002-rust-axum-sqlx-postgresql.md) | Rust (axum + sqlx) and PostgreSQL, orchestrator as template | Proposed | 2026-10-11 |
| [0003](./0003-orchestrator-of-existing-services.md) | universesimulator orchestrates; data ownership split | Proposed | 2026-10-11 |
| [0004](./0004-warehouses-are-pois-and-inventory-holders.md) | Warehouses are persistence POIs and inventory holders | Proposed | 2026-10-11 |
| [0005](./0005-political-hierarchy-and-federations.md) | Political hierarchy from social; federations govern supply | Proposed | 2026-10-11 |
| [0006](./0006-route-graph-and-per-hop-legs.md) | Weighted warehouse route graph, Dijkstra, per-hop legs | Proposed | 2026-10-11 |
| [0007](./0007-supply-orders-published-to-mission.md) | Supply orders published to the mission service | Proposed | 2026-10-11 |
| [0008](./0008-pricing-distance-supply-demand.md) | Pricing: supply/demand index, local urgency, distance freight | Proposed | 2026-10-11 |
| [0009](./0009-treasury-escrow-and-monetary-policy.md) | Rewards escrowed from the federation treasury; minting | Proposed | 2026-10-11 |
| [0010](./0010-simulation-tick.md) | Simulation tick: time-scaled flows, single writer | Proposed | 2026-10-11 |
| [0011](./0011-keycloak-auth-in-rust.md) | Keycloak authentication in Rust | Proposed | 2026-10-11 |
| [0012](./0012-off-mission-warehouse-deliveries.md) | Off-mission warehouse deliveries from the game server | Proposed | 2026-10-11 |
| [0013](./0013-villages-aggregate-their-warehouses.md) | Villages are the simulation nodes; they aggregate their warehouses | Proposed | 2026-10-12 |
| [0014](./0014-ore-chain-refined-goods-moved-by-players.md) | The ore chain: refined goods, goods moved by the players, turn-in at a town hall | Proposed | 2026-11-06 |
| [0015](./0015-mission-tiers-and-economy-scale.md) | Mission tiers, and one scale for the whole economy | Proposed | 2026-11-09 |
| [0016](./0016-issuer-kind.md) | The issuer's kind is data: ARES is a corporation | Proposed | 2026-11-10 |
| [0017](./0017-off-mission-sales.md) | Off-mission sales: the issuer buys what no mission counted | Proposed | 2026-11-11 |
| [0018](./0018-one-job-per-mission.md) | One job per mission: deliveries and refinings of their own | Proposed | 2026-11-11 |
| [0019](./0019-inspections.md) | Inspections: a mission that moves no goods | Proposed | 2026-11-11 |
| [0020](./0020-breakdowns.md) | Breakdowns: ARES Machinery has a machine repaired | Proposed | 2026-11-11 |
| [0021](./0021-offered-missions-follow-current-prices.md) | Offered missions follow the current prices | Proposed | 2026-11-28 |
| [0022](./0022-infra-repairs.md) | Infra repairs: ARES Infra has what players damaged repaired, and the culprit pays | Proposed | 2026-12-08 |
| [0023](./0023-laws-judge-the-damage.md) | The laws of the village judge the damage | Proposed | 2026-12-27 |
| [0024](./0024-forecasts.md) | Forecasts: the engine played ahead, in memory | Proposed | 2026-12-30 |
| [0025](./0025-distances-by-road.md) | Distances by the roads of the game | Proposed | 2026-12-30 |
| [0026](./0026-the-past.md) | The past, read at round instants | Proposed | 2026-12-29 |
| [0027](./0027-events-of-the-villages.md) | The events of the villages: one shape, a source for each kind | Proposed | 2026-12-29 |
| [0028](./0028-planned-events.md) | Events people plan, beside those drawn | Proposed | 2026-12-29 |
| [0029](./0029-scenarios.md) | Scenarios: several events told as one story | Proposed | 2026-12-29 |
| [0030](./0030-what-players-did.md) | What players did: one shape, a source for each kind | Proposed | 2026-12-30 |
| [0031](./0031-stock-changes.md) | Stocks read and written at once, and a history of their changes | Proposed | 2026-12-30 |
| [0032](./0032-acting-widely.md) | Acting widely: many thresholds, shortages, missions written by hand | Proposed | 2026-12-30 |
