-- The service no longer plays NPCs: their clients do (the cluster client for
-- those no other client holds). What they do, where they work, their shifts
-- are their clients'. The service keeps their identity, and their planet
-- (their clock).
--
-- What the service knew of them is not lost: it is set apart in `legacy_*`
-- tables, which the cluster client takes over once at its first start
-- (`GET /gateway/legacy`, then `DELETE`, which drops them). Their memory is not
-- carried over: the service of `develop` kept none.

ALTER TABLE npcs ADD COLUMN planet TEXT;
UPDATE npcs SET planet = NULLIF(place_where_work->>'planet', '') WHERE place_where_work IS NOT NULL;

CREATE TABLE legacy_npcs AS
SELECT id AS npc_id, role, role_locked, village_code, storekeeper_slot, schedule_pattern, action_profile,
       place_where_work, home, action_timing, action_config, enabled
  FROM npcs;
ALTER TABLE legacy_npcs ADD PRIMARY KEY (npc_id);

ALTER TABLE schedule_patterns RENAME TO legacy_schedule_patterns;
ALTER TABLE activity_actions RENAME TO legacy_activity_actions;
ALTER TABLE village_workplaces RENAME TO legacy_village_workplaces;

DROP INDEX IF EXISTS npcs_storekeeper_uq;
DROP INDEX IF EXISTS npcs_village;
ALTER TABLE npcs
    DROP COLUMN role,
    DROP COLUMN role_locked,
    DROP COLUMN village_code,
    DROP COLUMN storekeeper_slot,
    DROP COLUMN schedule_pattern,
    DROP COLUMN action_profile,
    DROP COLUMN place_where_work,
    DROP COLUMN home,
    DROP COLUMN meal_place,
    DROP COLUMN mandatory_place,
    DROP COLUMN action_timing,
    DROP COLUMN action_config,
    DROP COLUMN first_spawn_at;

DROP TABLE npc_memories;
DROP TABLE npc_tasks;
