-- The events people plan for a village (ADR 0028), beside those drawn from the seed. Never deleted: the convoys that
-- passed count in the rank of the next ones, by which the game knows who came with which.
CREATE TABLE planned_events (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    village_id   UUID NOT NULL REFERENCES villages (id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,
    starts_at    TIMESTAMPTZ NOT NULL,
    planned_by   TEXT NOT NULL,
    planned_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    cancelled_by TEXT,
    cancelled_at TIMESTAMPTZ,
    -- Of the kinds the tick has to begin: when it did.
    begun_at     TIMESTAMPTZ
);
CREATE INDEX planned_events_village ON planned_events (village_id, starts_at) WHERE cancelled_at IS NULL;
