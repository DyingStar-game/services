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
- **A mission written by hand** (`/api/admin/written-missions`) has one to five steps, done in order: go to a village
  (`visit`), bring a good to a warehouse (`deliver_material`), carry one from a warehouse to another (`transport`). The
  game already plays these for the simulator's own missions, so it needs nothing new. A transport is refused when the
  village does not have the good, and until the mission is over no other mission counts on the same crates
  (`written_takes`). It pays nothing, or up to 100,000 credits. The mission service holds it, `written_missions` says
  it is ours to withdraw.
- **Who offers it pays it** (maintainer, 2026-12-30): a power, a village or a company of the world, from its own
  purse; never a player's corporation. When it is too poor the mission is refused, and its power may send it money
  (`/written-missions/issuers/{id}/funds`): a transfer between two treasuries of `economie`, nothing is created.
  Only the power's own treasury is ever filled by new money, as before ([0009](./0009-treasury-escrow-and-monetary-policy.md)).
- **The narration may do all of the story**: breakdowns, shortages and paid missions too. It could not tell a
  breakdown otherwise. The thresholds stay with admins: they are the economy's, not the story's.
  To tell of the economy as it is, it reads the whole Admin API but `doings`, which names players.

## Consequences

- What ran out is gone from the world, and mined or carried again: no other way to lack it was found honest.
- A new kind of step is a variant of `Step`, its objective, and its form in the panel; it is tried in the game first.
