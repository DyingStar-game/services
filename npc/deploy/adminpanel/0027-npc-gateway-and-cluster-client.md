# 0027. NPCs after the gateway: the service for who they are, the cluster client for how they live

- **Status:** Proposed
- **Date:** 2026-11-29
- **Deciders:** maintainer, back team (`npc`)
- **Scope:** Game services (`npc`), Frontend
- **Amends:** [ADR 0026](./0026-npc-section.md) (the NPCs section)
- **Builds on:** [ADR 0024](./0024-game-services-social-first.md),
  [ADR 0023](./0023-keycloak-authentication.md)

## Context

Since ADR 0026 the back team split the `npc` service (`DyingStar-game/services` › `npc/`, branch
`feat/npc-llm-harness`, read 2026-11-29; not on `develop` yet):

- **The service is now a gateway** (`docs/NPC_GATEWAY.md`, `MIGRATION_CLIENT_CLUSTER.md`). It
  plays no NPC. It keeps **who the NPCs are** (Keycloak account, names, planet, the gateway
  token whose client declared them), **the gateway tokens** (an NPC client's key, how many NPCs
  it may declare, vehicles, the game services granted), **moderation** (silence, move, stop,
  kick, quarantine, ban, an audit; a client's memory read on request; a game master's dialogue)
  and the events. Its Admin API keeps the person's token and the same roles (reads `moderator`+,
  writes `admin` / `supervisor`).
- **NPC clients play them** (`npc-client`): each declares its NPCs to the gateway, gives them a
  role, keeps their memory and how they live in its own SQLite. **The project runs one in the
  cluster** ("the cluster client"), which plays the project's NPCs (storekeepers, villagers).
- What ADR 0026's views relied on **left the service with the runtime**: creating NPCs (clients
  declare them now), spawn / despawn, reassign, the roster's role / village / places / pattern,
  shift patterns and their import, the activity → actions mapping, village workplaces, manual
  tasks, per-NPC logs. The service's routes for them are gone.

The back team put those features back **in the cluster client** (`src/client/operator.rs`), with
the **same routes and shapes** as the former `/api/admin/…` without `/admin`
(`npc/client-openapi.yaml`, tag Operator): `/api/schedule/…`, `/api/villages…`,
`/api/task-kinds`, `/api/npcs/{id}/tasks…`, `/api/npcs/{id}/logs`, plus `GET|PATCH
/api/npcs/{id}/config` (its role, village and slot, and fields set by hand over its role:
pattern, actions, places, timing and config of its actions; `null` = back to its role) and
`POST /api/npcs/{id}/reassign`; and the client's own `POST /api/npcs/{id}/pause|resume`,
`POST /api/npcs` (declare). The gateway never carries them: it is a relay and a control point,
the data is the client's.

The cluster client's API is a **Service ClusterIP** `service-npc-cluster-client:9500` (chart
`service-npc`, `kubernetes` repository), never routed out of the cluster, guarded by **one
token** (`NPC_CLIENT_API_TOKEN`, Secret `service-npc-cluster-client-api`, key `token`, which the
chart `dyingstar-admin` reads too). It has no notion of a person: `X-Npc-Actor` names who changes
something (kept as `createdBy` / `updatedBy`, logged).

## Options considered

1. **The BFF calls the cluster client directly** for how the NPCs live, with its token, after
   checking the person's permission; the service for who they are, tokens and moderation. Two
   upstreams for one section; no change for the service.
2. **The gateway relays** the panel's calls to the cluster client. One upstream, but the
   gateway would carry data and per-client routes: refused by the back team (the gateway stays
   a relay and a control point).
3. **Drop the features** (moderation orders instead of tasks, no routines in the panel).
   Simplest; loses what the maintainer asked for in ADR 0026.

## Decision

We will take **option 1**.

### The per-service pattern, amended

| Piece | `npc` (service) | `npc-client` (the cluster client) |
|---|---|---|
| Configuration | `NPC_URL` (unchanged) | `NPC_CLIENT_URL` (cluster: `http://service-npc-cluster-client:9500`) and `NPC_CLIENT_TOKEN`; unset, its views are hidden |
| Contract | `contracts/src/npc/openapi.yaml`, re-pinned: identity, settings, events, **moderation, remote NPCs, gateway tokens** (documented by the back team for this) | `contracts/src/npc-client/openapi.yaml` (`npc/client-openapi.yaml`; `services.ts` › `contractPath`), same pinning rules (`commit: null` until pushed) |
| BFF | `clients/npc.ts`: the person's token on `/api/admin/*` | `clients/npcClient.ts`: the client's token (`Authorization: Bearer`), `X-Npc-Actor` = the person's username, after `requirePermission` |
| Permissions | `npc.view`, `npc.manage` (unchanged); gateway tokens: reads `npc.view`, writes `npc.manage` (the service checks `admin`) | the same two: the client checks only its token, **the BFF is the only guard** |

The panel's routes `/api/npc/…` keep their paths where the feature is the same, the BFF picking
the upstream: logs, tasks, task kinds, schedules, villages → the client; `spawn` / `despawn`
become `resume` / `pause` (the client's: whether it plays the NPC; the global switch stays the
service's); `reassign` → the client; `PATCH /npcs/{id}` splits into the service's (names,
planet, notes) and `PATCH /npcs/{id}/config` (the client's); creating NPCs → the client's
declare (`POST /api/npcs`, within its token's limit); bulk delete → the service's
`bulk-delete`. New: `/api/npc/gateway-tokens…` and `/api/npc/npcs/{id}/moderation`, `quiet`,
`move`, `stop`, `kick`, `quarantine`, `ban`, `remote/memories`, `remote/forget`,
`remote/dialogue`, `/api/npc/remote-npcs…`.

### The views, amended

- **Header** — the global switch (service). **Add NPCs** declares N to the cluster client. **Remove
  NPCs**: pause / resume (client), delete (service, `bulk-delete`, the word typed).
- **Roster** — the service's NPCs (names, token, planet, live state from the gateway: connected,
  current action, its source `client` / `moderation`), with the cluster client's role and
  village when it plays them; pause / resume per row.
- **Routines**, **Villages** — unchanged, on the client.
- **Tokens** (new tab, `npc.view`) — the gateway tokens: label, NPCs held / max, connected,
  vehicles, services granted (read / write each), the cluster client's marked `provisioned`;
  `npc.manage`: create (the key shown once, copied), change limit and grants (warned: its NPCs'
  channels close), rotate the key (shown once), delete (the word typed: its NPCs go too).
- **An NPC** — overview (service + client), **moderation** (new: silence with a duration — a
  moderator must give one, at most 1 h —, lift it; move to a position, a place it sees, or home;
  stop; kick, quarantine, ban with a required reason, lifting them for `admin`; the audit; its
  memory read on request, said to be its client's word; a dialogue tree given or opened for a
  player), routine, tasks, logs, events, configuration (the client's: role, village, slot, and
  each field set by hand or back to its role; an NPC played on a definition says so and is not
  editable).

## Consequences

- A second upstream and contract for one section, and a shared secret the BFF holds; the client
  trusts the BFF for who may write (no per-person check behind it), so `npc.manage` must guard
  every write route to it, and its URL must never reach the browser (ADR 0011).
- The NPC's page mixes two sources: an NPC not played by the cluster client (another client's)
  has no routine, tasks, logs or configuration here; the page says so.
- Logs stay in memory in the client (lost when it restarts), polled as before.
- The cluster client has one replica (SQLite): its API is down while it restarts; its views show
  the service unreachable meanwhile, the service's views keep working.
- Tests: `createNpcMock` reshaped on the new service contract (no runtime fields), a new
  `createNpcClientMock` for the client's routes, both following the code (`admin/*.rs`,
  `client/operator.rs`, `client/api.rs`).

### Open questions

1. Rights: the gateway tokens' writes need `admin` in the service; should the panel ask for a
   distinct permission (`npc.tokens`) rather than `npc.manage`?
2. Several clients: only the cluster client is reachable from the panel; other clients' NPCs are
   moderated through the gateway only. Is that enough?
3. The back team: push `npc` and `client-openapi.yaml` to `develop`, then re-pin.
