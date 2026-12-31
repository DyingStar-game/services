-- The companies of a power (ARES's subsidiaries), corporations in social: who heads each one lives in a village
-- (`seat_village_id`), a citizen like the others until a player speaks to them.
CREATE TABLE IF NOT EXISTS companies (
    corporation_id UUID PRIMARY KEY,
    federation_id UUID NOT NULL REFERENCES federations(id) ON DELETE CASCADE,
    ticker TEXT NOT NULL,
    name TEXT NOT NULL,
    head_title TEXT,
    seat_village_id UUID REFERENCES villages(id) ON DELETE SET NULL,
    UNIQUE (federation_id, ticker)
);
-- The citizens who count for players: the monthly transfers leave them where they are (`crowd_transfer_days`).
CREATE TABLE IF NOT EXISTS village_kept (
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    citizen BIGINT NOT NULL CHECK (citizen >= 0),
    PRIMARY KEY (village_id, citizen)
);
