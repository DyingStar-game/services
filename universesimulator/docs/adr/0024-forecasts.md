# 0024. Forecasts: the engine played ahead, in memory

- **Status:** Proposed
- **Date:** 2026-12-30
- **Deciders:** WarpZone
- **Scope:** universesimulator, adminpanel (Nebula)

## Context

A setting of a village's economy (a wage, a rent, the work the power guarantees) shows its effect days later. Staff had
to save it to live players and wait. Nebula, the map-first admin app, is to show the effect first.

## Options considered

1. **A copy of the database**, ticked faster: exact, but heavy, and the tick talks to other services.
2. **A formula in the panel**: light, but a second model that drifts from the engine.
3. **The engine's own pure steps, played ahead in memory.**

## Decision

We will take option 3: `population::forecast` runs `vital::step` and `economy::step`, and the village's flows, from its
present state. `POST /api/admin/villages/{id}/forecast` returns the curves as set today and, beside them, with what is
tried (`forecast::LEVERS`, and the deliveries players are supposed to make). It writes nothing.

- Both curves use the engine's seed: they differ by what was changed, never by luck.
- What players will bring is not guessed: no supply mission has ever been completed when this is written, so there is no pace to learn from.
  It is an assumption the reader sets, 0 by default.
- Left out: migrations between villages, notables' wealth, missions under way. A forecast is an estimate, and the
  screen says so.
- At most 30 days, and at most a point an hour for a week (longer ones are thinned out).

## Consequences

- A new rule of the economy reaches the forecasts as soon as it is in `economy::step`.
- A new setting is tried once it is added to `LEVERS` and to `VillageLever` in the contract.
