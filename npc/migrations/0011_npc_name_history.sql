-- Every name an NPC was known by in game (`npc::provision::rename`): for its
-- moderation, which follows the NPC (its id), never its name. No foreign key:
-- like the moderation audit, the history outlives a deleted NPC.
CREATE TABLE npc_names (
    id        BIGSERIAL   PRIMARY KEY,
    npc_id    UUID        NOT NULL,
    old_name  TEXT        NOT NULL,
    new_name  TEXT        NOT NULL,
    -- `token <label>` (its client) or a staff member.
    by_whom   TEXT        NOT NULL,
    -- A client's own rename (rate-limited), or a staff member's.
    by_client BOOLEAN     NOT NULL,
    at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX npc_names_npc ON npc_names (npc_id, id DESC);
