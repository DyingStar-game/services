# 0031. Stocks read and written at once, and a history of their changes

- **Status:** Proposed
- **Date:** 2026-12-30
- **Scope:** `universesimulator`, `inventory`

## Context

At each step (every five minutes, twice) the engine asked `inventory` for each warehouse in turn, then wrote
each level in turn: 2.1 ms a level, measured in dev. With 500 warehouses and 150 goods that is 75,000 levels,
over two and a half minutes for one pass. `stock_history` got a line for each pair at each step: in dev, 321 of
76,922 lines said anything new.

## Decision

- **`POST /api/internal/holders/{holderType}/stacks`** in `inventory`: the stacks of up to 1000 holders, in two
  queries. The engine, and the pages of a village and of a warehouse, read through it.
- **Levels and what the flows carry are written in one statement each.** Flows store what they moved even when
  they stop halfway.
- **`stock_history` keeps the changes only**: a line holds until the next one of its warehouse and resource.
  Past two days, the last line of each hour is kept; past the history kept, the line that still held then.
  This sweeping runs once an hour.

## Consequences

- Measured on 76,608 pairs, all changed: levels written in 1.1 to 2.6 s, history in 2 s; 0.1 s when nothing changed.
- `inventory` must be deployed before the simulator.
- `GET /stock-history` gives a point at each change and one just before it: lines stay flat between changes.
- A time when the engine was stopped reads as the last known level, no longer as unknown.
- Crediting and debiting the goods of a flow is still one call each: to group when flows are many.
