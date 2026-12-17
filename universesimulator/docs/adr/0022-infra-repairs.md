# 0022. Infra repairs: ARES Infra has what players damaged repaired, and the culprit pays

- **Status:** Proposed
- **Date:** 2026-12-08
- **Deciders:** gghh2 (product choices, 2026-12-08); to be reviewed by the team
- **Scope:** universesimulator, game (server: Charpy damage reports and the repair wrench), keycloak roles

## Context

Charpy, the game's damage module, makes objects take real blows: crates, pallets, containers, lampposts,
vehicles. A damaged object stays damaged until someone mends it with the repair wrench. Nothing makes a
player go and repair what someone else broke, and nothing makes breaking things cost anything.

Breakdowns (ADR 0020) already offer a repair mission for a village machine, but there the simulator breaks
the machine itself, at random. Here the damage is real and the game server is the one who sees it.

## Options considered

1. **The game server lists every damaged object every minute (state only), like the machines.** Simple,
   but a prop falls asleep 10 s after the last player leaves: a crate dented by a passing truck in the
   desert would almost never be listed, and "not listed" would close its report.
2. **The game server reports a damage when a blow takes the object under the threshold, and resyncs.**
   What is reported stays reported until a positive fact closes it (repaired, gone, long unseen).
3. **The game server charges the fine itself** (`svc-game` can already debit a player). It cannot know how
   much a replayed debit took, has several servers on one planet and no tick lock, and cannot notify.
4. **The simulator charges the fine**, at mission completion, with the amount actually paid.

## Decision

We take options 2 and 4.

- **Reported by the game server.** `PUT /api/internal/damages` (role `usim:deliver`):
  `{scene, damages: [{id, kind, position, health, culprit, vehicle, inUse}], repaired: [{id, playerId,
  holderId}], gone: [id]}`. The game server sends an object when a blow takes its worst zone under 60 %
  health, then again at each resync while it is still damaged. Repaired and gone objects close their open
  report first, then the damaged ones are recorded. The answer lists the reports open on the planet:
  `{known, open: [{objectId, damageId, missionId}]}`. Table `damage_reports` (migration 0017), one open
  report per object.
- **Given to the nearest active village, however far.** It offers the mission at its town hall, wherever
  the object lies (a crate lost 30 km out in the desert included). A report that has a mission keeps that
  village; its distance follows the object.
- **The mission** is the mission service's `manual` objective, like a breakdown's: category `divers`,
  giver `{faction, division: infra}`, one player, three hours, `autoComplete`.
  - Its reward is 1 500 credits for the work, plus 350 credits per km of drive out of the village, capped
    at 40 km.
  - `payload.machineId` and `locationTo.position` name the object, so the game finds and locates it
    like a broken machine.
  - At most `SIM_DAMAGES_OPEN` (20) are published at once per federation, the oldest reports first;
    `0` stops them.
  - An untaken mission whose object moved to another price is cancelled and offered again at the new one.
- **Vehicles are offered only once abandoned.** A vehicle's report waits `SIM_DAMAGES_VEHICLE_IDLE_MINUTES`
  (10). Reported `inUse` (somebody drives it), it waits again, and an untaken mission is called off. A
  vehicle has no owner the server knows, only a driver of the moment: a repair offered on a truck
  somebody is still using would be taken by a stranger.
- **Repaired by the game, never gated by the mission.** The repair wrench works for anybody. When the
  stroke that brings the object back to the wrench's ceiling (80 %) lands:
  - the player who holds the mission repaired it: the game server confirms the objective with the
    mission service (which pays), then reports `repaired`;
  - nobody holds it: reported `repaired`, the mission is cancelled, nobody is paid;
  - another player holds it: reported `repaired` with `holderId`, the mission is cancelled, and the holder
    is paid `SIM_DAMAGES_COMPENSATION_SHARE` (0.5) of the reward for the trip, out of the treasury, under
    the key `infra-comp:{report}`. The repairer is paid nothing.
- **The culprit pays what the federation paid.** The game server says who caused the damage: the driver
  of the damaged vehicle, else the driver of the vehicle that hit it, else the player who has just dropped
  or spilled the object. It is read when the report is made only, never from a later blow. Once a reward
  or a compensation was paid:
  - the same amount is debited from the culprit (`fee`, key `infra-fine:{report}`) and credited back to
    the treasury;
  - a culprit who cannot pay it all is debited what they hold (a balance never goes below zero), and
    loses one point of `divers` standing per 100 credits left unpaid, at most 100 points a fine;
  - the amount debited is written before the debit and lowered only after a refused one, so a replay
    takes nothing twice; the fine is marked settled by one update, and only that one applies the standing
    and notifies the player (`infra.fine`). `SIM_DAMAGES_FINES=false` settles fines at zero.
  - Breaking then repairing oneself on mission nets zero; a pair where one takes the mission and the
    other repairs earns half the reward and is fined half: nothing to gain.
  - No culprit known (an admin's hammer, weather, a crash): no fine.
- **Closed only on a fact.** A report is closed by `repaired`, by `gone` (the object was deleted), or as
  `expired` after `SIM_DAMAGES_UNSEEN_DAYS` (7) without a word from any game server. Its mission, if any,
  is cancelled. A completed mission read by the tick closes its report too, should the game's word be lost.

## Consequences

- The simulator's client `svc-universesimulator` needs `economie:wallet:read`, `economie:wallet:debit`
  and `social:standing:write` (kubernetes, `keycloak-managed`).
- The unpaid part of a fine lowers the character standing, not the moderation reputation: unpaid fines
  must never mute nor suspend an account. There is no debt: a player with no credits pays in standing
  only. A debt ledger in the economy service is the follow-up if it is farmed with empty accounts.
- The victim of a ramming who then drives off in their own damaged truck is its culprit: the rule is
  simple and symmetric; to revisit with playtests.
- A truck parked more than 10 minutes beside its idle driver gets a repair mission. A later refinement:
  "no player within N metres" rather than "no driver".
- Objects in space, and planets without a federation, are not reported. Buildings join when they get a
  Charpy body; parts to bring for a repair (as for vehicles) are left for later.
- A compensation is paid to the holder named by the game server at the time of the repair; one who gave
  the mission up in the minute before may still be paid.
