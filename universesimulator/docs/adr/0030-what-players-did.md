# 30. What players did: one shape, a source for each kind

Date: 2026-12-30

## Status

Proposed

## Context

Off-mission sales, warehouse deliveries, damages and repairs are written down, each in its table, and none could be
read: the staff saw their effects on stocks and treasuries, not who did them.

## Decision

`GET /api/admin/doings` lists them together, the latest first, by village, player or kind. They share one shape; each
kind is a source (`src/db/doings.rs`), so that a new one is a new source and nothing else. A page is asked by date
(`before`), and each source reads at most a page through its own index. Nothing more is stored, nothing can be changed.

## Consequences

- A reader needs to know no table, and shows a kind it has no words for as it is.
- What is done on a mission stays with the mission service, and what is mined or crafted is not known here.
