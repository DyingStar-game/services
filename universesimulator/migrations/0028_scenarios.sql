-- Several events told as one story (ADR 0029): kept once, played in the village of one's choice.
CREATE TABLE scenarios (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name       TEXT NOT NULL,
    -- [{"kind": "inspection", "after": 7200}]: seconds after the step before it.
    steps      JSONB NOT NULL,
    written_by TEXT NOT NULL,
    written_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- What was planned together, under the name it had then: the scenario may have changed since.
CREATE TABLE event_runs (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name       TEXT NOT NULL,
    planned_by TEXT NOT NULL,
    planned_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
ALTER TABLE planned_events ADD COLUMN run_id UUID REFERENCES event_runs (id);
CREATE INDEX planned_events_run ON planned_events (run_id) WHERE run_id IS NOT NULL;
