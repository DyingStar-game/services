-- A shortage (ADR 0032): the good that ran out, and when it was back at its threshold.
ALTER TABLE planned_events ADD COLUMN resource_id UUID REFERENCES resources (id) ON DELETE SET NULL;
ALTER TABLE planned_events ADD COLUMN over_at TIMESTAMPTZ;

-- The missions people wrote (ADR 0032): the mission service has them, this says whose they are.
CREATE TABLE written_missions (
    mission_id UUID PRIMARY KEY,
    village_id UUID NOT NULL REFERENCES villages (id) ON DELETE CASCADE,
    title_en   TEXT NOT NULL,
    title_fr   TEXT NOT NULL,
    credits    BIGINT NOT NULL,
    written_by TEXT NOT NULL,
    written_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX written_missions_expiry ON written_missions (expires_at);
