-- A player's report of an NPC (what it said, how it behaved), for the staff to read.
CREATE TABLE npc_reports (
    id          BIGSERIAL   PRIMARY KEY,
    npc_id      UUID        NOT NULL,
    reporter    UUID        NOT NULL,
    reason      TEXT        NOT NULL CHECK (reason IN ('speech', 'behaviour', 'other')),
    note        TEXT        NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    handled_by  TEXT,
    handled_at  TIMESTAMPTZ
);
CREATE INDEX npc_reports_open ON npc_reports (id DESC) WHERE handled_at IS NULL;
CREATE INDEX npc_reports_by ON npc_reports (reporter, created_at);
