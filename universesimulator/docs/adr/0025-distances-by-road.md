# 0025. Distances by the roads of the game

- **Status:** Proposed
- **Date:** 2026-12-30
- **Deciders:** WarpZone
- **Scope:** universesimulator, adminpanel (Nebula), kubernetes

## Context

The import links each village to its nearest neighbours and took the straight line as the distance (ADR 0006, 0013). The
game has roads, and they wind: M0001 to M0003 is 18 km as the crow flies, 41 km by road. The planner chose suppliers and
the freight was paid (ADR 0008) for a journey nobody can drive.

## Options considered

1. **The admin panel measures and writes the distances**: nothing new here, but a new village stays wrong until someone
   opens the panel, and the route is then an admin's, which the import leaves alone.
2. **The world file gives them**: a second copy of the map, to write again each time it changes.
3. **The import reads the roads the game publishes** with its terrain.

## Decision

We will take option 3. The import (and its replay by the tick) reads the road tiles of the planet (`TERRAIN_URL`) and
finds the shortest way along them between linked villages (`roads::network`). Every village of the planet is a crossroads,
simulated or not: roads stop at their outskirts.

- A route without a road, or whose road is three times longer than the straight line, keeps the straight line.
- A distance written by an admin or in the world file is never changed.
- The result is kept with the routes, and worked out again only when the roads published, the villages or the routes
  change. When the terrain cannot be read, what was known stays.
- Neighbours are still chosen as the crow flies.
- `GET /api/admin/roads` gives the lines, for the map: they are worked out in one place.

## Consequences

- Longer routes pay more freight, and the planner may choose another supplier. Orders already made keep their distance.
- Without `TERRAIN_URL`, or on a body without published roads, nothing changes.
- The format of the tiles is the game's (`modifier_pack.gd`, "DSMP v1"): a change of it is made here too.
