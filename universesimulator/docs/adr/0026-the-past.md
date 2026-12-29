# 26. The past, read at round instants

Date: 2026-12-29

## Status

Proposed

## Context

The tick writes the stocks down every five minutes and keeps them for `SIM_HISTORY_DAYS`; the population is counted by
the day. It could be read for one resource of one village at a time. Showing the whole map as it was, and moving through
time, needs all the villages at once.

## Decision

`GET /api/admin/past?days` gives, for every village (or one), its stocks and its population at round instants: at most 96,
their step growing with the time looked at. Each value is the last one written down before its instant, looked up through
the index of the history. Nothing more is stored.

## Consequences

- The caller gets the whole time in one answer and moves through it without asking again.
- The cost grows with the villages and their resources, not with the length of the history.
- What is not written down is not in it: thresholds, routes, orders and settings are today's.
