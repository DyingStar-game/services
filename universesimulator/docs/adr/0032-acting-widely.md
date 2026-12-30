# 0032. Acting widely: thresholds of many villages, shortages, missions written by hand

- **Status:** Proposed
- **Date:** 2026-12-30
- **Scope:** `universesimulator`

## Decision

- **`PUT /api/admin/village-policies/many`** sets the thresholds of one good in many villages, all or none.
- **A shortage** is one more kind of event ([0027](./0027-events-of-the-villages.md), [0028](./0028-planned-events.md)):
  the good a village has the most of, beside its threshold, runs out. It is debited from `inventory`, as consumption
  is; the engine then orders deliveries as it does for any shortage. It lasts until the good is back at its
  threshold. The treasury pays the deliveries.
- **A mission written by hand** (`/api/admin/written-missions`) sends players to a village: a `visit`, the kind the
  inspections already use in the game, complete on arrival. It pays nothing, or credits of the treasury, 100,000
  at most. The mission service holds it, `written_missions` says it is ours to
  withdraw.
- **The narration may do all of the story**: breakdowns, shortages and paid missions too. It could not tell a
  breakdown otherwise. The thresholds stay with admins: they are the economy's, not the story's.

## Consequences

- What ran out is gone from the world, and mined or carried again: no other way to lack it was found honest.
- Other kinds of objectives would each need their own form, and to be tried in the game first.
