# 27. The events of the villages: one shape, a source for each kind

Date: 2026-12-29

## Status

Proposed

## Context

Inspections and convoys are drawn from the seed and the clock (`population::events`), and the game reads those of a
village as they come near. Machines break down and their repair is offered (ADR 0020). Nobody could see all of it at once,
nor what comes next week. There are three kinds today; there will be many more.

## Options considered

1. **A list for each kind**, with its own fields: each new kind changes the contract, the panel, its colours and its texts.
2. **One list, one shape**, and a catalogue that says what each kind is.

## Decision

We will take option 2. `GET /api/admin/events?days&village` gives `kinds` (an id, a name in the languages of the game, a
family, whether it is known days ahead) and `events` (a kind, a village, from, to, what it bears on). Each kind is a
`Source` of `src/events/`; a new one is a file and a line in `SOURCES`.

- A **family** (security, people, technical) is what one filters and colours by: there are few, however many kinds.
- What happens at an hour of the village's own day says so (`villageHour`): the simulator does not know its sun.
- Drawn events come from the draw the game reads: a test compares them.

## Consequences

- Who shows events must accept a kind and a family it has never met.
- Nothing is stored: a change of a setting (`event_*`) changes what is foreseen.
