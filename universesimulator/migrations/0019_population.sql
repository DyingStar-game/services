-- Population engine (reflexions 2026-12-10): citizens of the villages as cohorts (place x life stage),
-- settings that can be changed live, one clock distinct from `SIM_TIME_SCALE`, a daily history.
-- Nothing here acts on the economy: the engine starts in observation mode (`enabled = false`).

-- Settings: default -> village type -> one village, same layering as the world file's profiles.
-- A key that is absent falls back to the code's neutral default (`population::settings`).
CREATE TABLE IF NOT EXISTS population_settings (
    scope TEXT NOT NULL,
    -- '' for the default scope, the village type for 'type', the village id for 'village'.
    scope_key TEXT NOT NULL DEFAULT '',
    key TEXT NOT NULL,
    value DOUBLE PRECISION NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (scope, scope_key, key),
    CONSTRAINT population_settings_scope CHECK (scope IN ('default', 'type', 'village'))
);

-- One row: the demographic clock. `years` is the demographic age of the world; the step is hourly.
CREATE TABLE IF NOT EXISTS population_state (
    id BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (id),
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    -- Seed of the random draws, recorded so an experiment can be replayed.
    seed BIGINT NOT NULL DEFAULT 0,
    years DOUBLE PRECISION NOT NULL DEFAULT 0,
    last_step_at TIMESTAMPTZ
);
INSERT INTO population_state (id) VALUES (TRUE) ON CONFLICT DO NOTHING;

-- Cohorts: the living, by place and life stage. A place is the POI's uuid: a village today, a district later.
-- Initialised once from `villages.population`, which stays the starting value (the political refresh rewrites it).
CREATE TABLE IF NOT EXISTS population_cohorts (
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    stage TEXT NOT NULL,
    count BIGINT NOT NULL DEFAULT 0 CHECK (count >= 0),
    -- Fraction of a person carried to the next step (draws are whole people).
    carry DOUBLE PRECISION NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (village_id, stage),
    CONSTRAINT population_cohorts_stage CHECK (stage IN ('child', 'adult', 'elder'))
);

-- One row per village and demographic day: what an observation run reads.
CREATE TABLE IF NOT EXISTS population_history (
    day DATE NOT NULL,
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    children BIGINT NOT NULL,
    adults BIGINT NOT NULL,
    elders BIGINT NOT NULL,
    births BIGINT NOT NULL DEFAULT 0,
    deaths BIGINT NOT NULL DEFAULT 0,
    arrivals BIGINT NOT NULL DEFAULT 0,
    departures BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (day, village_id)
);

-- Flows can be kept per thousand inhabitants. Existing rows keep their final rate (`per_thousand = false`);
-- a flagged row's `rate_per_hour` is the rate for 1000 people, multiplied by the village's population at each
-- tick. Needed before the population acts on the economy, and before food is added.
ALTER TABLE village_flows ADD COLUMN IF NOT EXISTS per_thousand BOOLEAN NOT NULL DEFAULT FALSE;
