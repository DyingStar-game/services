# 0023. The laws of the village judge the damage

- **Status:** Proposed
- **Date:** 2026-12-27
- **Deciders:** to be reviewed by the team
- **Scope:** universesimulator; amends the fine of [0022](./0022-infra-repairs.md)

## Context

The fine of ADR 0022 is written in the code: always the cost of the repair, for everybody, everywhere.
Narrators must be able to change it, and other offences are coming. The `law` service holds the laws of
every power, whoever holds it, and settles the fines.

## Decision

- With `LAW_API_URL` set, once a repair or a compensation was paid, the damage is reported to the law
  service (`act: damage`, the cost paid and the kind of object as measures) under the key
  `infra-fine:{report}`, and the report is marked settled here with nothing taken. The law service
  debits, credits the treasury, takes the standing and tells the player.
- The damage is judged under the law in force **when it was reported**, not when it was repaired.
- Each tick tells the law service which villages each federation governs, and the commune of each: the law
  service reads the levels between them from Social, and applies the laws of every one.
- A fine whose debit was already planned here is finished here, under its own key: nothing is taken twice.
- Without `LAW_API_URL`, or with `SIM_DAMAGES_FINES=false`, nothing changes.

## Consequences

- **No law on damage, no fine.** Before setting `LAW_API_URL`, write the law (the admin panel has a
  template that costs what the repair cost, as today).
- The law service unreachable: the report stays open and is sent again at the next tick.
- `svc-universesimulator` needs `law:jurisdiction:write` and `law:report`.
