-- Infra repairs (ADR 0022). A game server reports the objects really damaged (Charpy, under 60 % health);
-- the simulator offers each one's repair as a mission of the federation's infrastructure division, and
-- charges what it paid to the player who caused the damage.
CREATE TABLE IF NOT EXISTS damage_reports (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- The game object (a crate, a lamppost, a vehicle): its network uuid.
    object_id UUID NOT NULL,
    federation_id UUID NOT NULL REFERENCES federations(id) ON DELETE CASCADE,
    -- The nearest active village when reported, however far: it gives and offers the mission.
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    -- A slug the game gives: crate, pallet, container, lamppost, truck...
    kind TEXT NOT NULL,
    vehicle BOOLEAN NOT NULL DEFAULT false,
    -- From its planet's centre, like a village's; distance_m to its village's centre.
    x DOUBLE PRECISION NOT NULL,
    y DOUBLE PRECISION NOT NULL,
    z DOUBLE PRECISION NOT NULL,
    distance_m DOUBLE PRECISION NOT NULL,
    health REAL NOT NULL,
    -- The player whose blow took it under the threshold, set when the report is made and never after.
    culprit_id UUID,
    reported_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Not offered before: a vehicle stands idle a while first.
    publish_after TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The mission open on the repair, NULL when none; `attempts` counts those it had (its missions' keys).
    mission_id UUID,
    published_at TIMESTAMPTZ,
    published_reward BIGINT,
    attempts INT NOT NULL DEFAULT 0,
    closed_at TIMESTAMPTZ,
    closed_as TEXT CHECK (closed_as IN ('repaired', 'gone', 'expired')),
    repaired_by UUID,
    -- Repaired by another player than the one who held the mission: that one is owed `compensation`.
    holder_id UUID,
    compensation BIGINT,
    -- What the federation paid for the repair (a reward, or a compensation), once paid.
    paid_out BIGINT,
    -- The fine: planned (what is debited, under one key), debited, the rest turned into lost standing.
    fine_planned BIGINT,
    fine_debited BIGINT,
    fine_standing BIGINT,
    fine_settled_at TIMESTAMPTZ
);

-- An object is reported once at a time.
CREATE UNIQUE INDEX IF NOT EXISTS damage_reports_open ON damage_reports (object_id) WHERE closed_at IS NULL;
CREATE INDEX IF NOT EXISTS damage_reports_federation ON damage_reports (federation_id);
