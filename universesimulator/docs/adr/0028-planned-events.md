# 28. Events people plan

Date: 2026-12-29

## Status

Proposed

## Context

The events of a village are drawn (ADR 0027). Those who tell the story of the game want an inspection or a convoy in a
village of their choice, and admins want to break a machine, without the game having to know the difference.

## Options considered

1. **Change the settings of the village** (`event_*`) for a while: moves every drawn event, and nobody chooses the moment.
2. **Store what is planned beside what is drawn**, and merge both where they are read.

## Decision

We will take option 2: the table `planned_events`, `POST /api/admin/events` and `DELETE /api/admin/events/{id}`.

- Each kind says how it is planned (`Plan`): who may, how long before, how far from another, and its effect in plain
  words. `GET /api/admin/events` gives it, with whether the caller may: who shows events needs no rule of their own.
- **Rights**: `narrator` and `narration_lead` (the roles of `law`) plan what moves no money (inspection, convoy);
  `admin` and `supervisor` plan everything. The narration has these routes alone of the Admin API.
- **As soon as the game is told**: two hours before an inspection, two days before a convoy, so that every machine
  changes the village's day at the same moment, and nobody jumps in front of a player.
- **Convoys stay three days apart and rank one after the other**, drawn or planned: the game knows by the rank who came
  with which convoy. A plan is never deleted, only marked cancelled.
- **A breakdown** waits for the tick, which breaks a machine as it does by itself; its repair is a mission the treasury
  pays (ADR 0020).
- What has not begun is called off; what has is not.

## Consequences

- A change of `event_convoy_every_days` can bring a drawn convoy close to a planned one, as it already moves them all.
- A planned breakdown counts among the open ones: fewer come by themselves meanwhile.
- While the simulation is paused a planned breakdown waits.
