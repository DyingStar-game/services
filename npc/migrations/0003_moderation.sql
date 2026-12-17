-- NPC Gateway (docs/NPC_GATEWAY.md). No foreign key to npcs: a remote NPC (a
-- player's own client) has no row there, and the audit outlives a deleted NPC.
CREATE TABLE npc_moderation (
    npc_id        UUID        PRIMARY KEY,
    muted         BOOLEAN     NOT NULL DEFAULT FALSE,
    -- NULL while muted = until lifted.
    muted_until   TIMESTAMPTZ,
    muted_by      TEXT,
    muted_reason  TEXT,
    -- A quarantined NPC is not spawned here and may not open a control channel.
    quarantined   BOOLEAN     NOT NULL DEFAULT FALSE,
    -- The account may not open a control channel.
    banned        BOOLEAN     NOT NULL DEFAULT FALSE,
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Nominative audit, kept apart from npc_events: not pruned with them, and
-- written synchronously so an intervention is never lost.
CREATE TABLE moderation_audit (
    id            BIGSERIAL   PRIMARY KEY,
    ts            TIMESTAMPTZ NOT NULL DEFAULT now(),
    npc_id        UUID        NOT NULL,
    kind          TEXT        NOT NULL,
    moderator_id  UUID        NOT NULL,
    data          JSONB       NOT NULL
);
CREATE INDEX moderation_audit_npc ON moderation_audit (npc_id, id DESC);
