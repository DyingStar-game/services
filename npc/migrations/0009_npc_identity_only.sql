-- The service no longer plays NPCs: their clients do (the house client in the
-- cluster for those no other client holds). What they do, where they work,
-- their shifts and their memory are their clients'. The service keeps their
-- identity, whether they may play, and their planet (their clock).
-- Their memory is not carried over: they start afresh with their client.

ALTER TABLE npcs ADD COLUMN planet TEXT;
UPDATE npcs SET planet = NULLIF(place_where_work->>'planet', '') WHERE place_where_work IS NOT NULL;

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
DROP TABLE village_workplaces;
DROP TABLE activity_actions;
DROP TABLE schedule_patterns;
