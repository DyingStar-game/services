-- Vehicles are granted to a remote NPC explicitly, with its key.
ALTER TABLE gateway_keys ADD COLUMN vehicles BOOLEAN NOT NULL DEFAULT FALSE;
