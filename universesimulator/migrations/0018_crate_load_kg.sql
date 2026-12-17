-- What a full crate of the resource weighs on a truck (kg), the crate and its barren rock included: a
-- truckload, the unit of the mission tiers, is as many crates as the bed holds and the payload bears
-- (simulation::tiers::truckload). NULL: its goods and an empty crate.
ALTER TABLE resources ADD COLUMN IF NOT EXISTS crate_load_kg DOUBLE PRECISION CHECK (crate_load_kg > 0);
