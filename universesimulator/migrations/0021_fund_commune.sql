-- What left a village fund for the commune (estates without an heir): money moved, kept to check the invariant.
ALTER TABLE village_funds ADD COLUMN IF NOT EXISTS to_commune BIGINT NOT NULL DEFAULT 0 CHECK (to_commune >= 0);
