# 29. Scenarios: several events told as one story

Date: 2026-12-29

## Status

Proposed

## Context

Those who tell the story of the game chain events: a wall of dust, an inspection two hours later, a convoy three days
after. They plan them one at a time (ADR 0028), and a wall of dust cannot be planned at all: the panel made it on the spot.

## Options considered

1. **The panel keeps the scenarios** and plans each event: it keeps nothing of its own, and several staff share them.
2. **The simulator plays a scenario step by step**, each waiting for the one before: nobody sees the whole beforehand.
3. **The simulator keeps the scenarios; playing one plans all of its events at once**, under one name.

## Decision

We will take option 3.

- `scenarios`: a name and up to 12 steps (a kind, a delay after the step before). One writes, changes and deletes only
  with kinds one may plan.
- `POST /api/admin/event-runs` plans several events in a village, **all or none**, each with its moment: who plays it works
  the moments out, since the simulator does not know the sun of the village, and shows them first. The simulator checks
  each as if it were planned alone, and between themselves.
- `DELETE /api/admin/event-runs/{id}` calls off what has not begun.
- **A wall of dust is an event like the others** (`src/events/dust_walls.rs`): the simulator makes the game's object three
  minutes before it arrives, upwind, with the wind the game has there (`weather`, `WEATHER_URL`). The panel no longer
  makes walls.
- **What is ours to begin** (a wall, a breakdown) is begun by a loop of ten seconds (`events::begin`), apart from the tick:
  a wall cannot wait five minutes, and a paused simulation does not undo what people chose. Each is claimed first, so
  that several replicas make one wall; one that fails is tried again for half an hour, then given up.

## Consequences

- The simulator writes in the game's persistence for the first time, `dust_wall` objects only.
- The numbers of the wall are the game's, copied by the panel's `scripts/dust-wall.mjs`.
- One village at a time.
