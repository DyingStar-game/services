-- A gateway token opens the gateway for several NPCs, up to its limit. It
-- replaces the one-key-per-NPC table; existing keys become tokens of one NPC.
CREATE TABLE gateway_tokens (
    id          UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    label       TEXT        NOT NULL CHECK (char_length(label) BETWEEN 1 AND 100),
    key_hash    BYTEA       NOT NULL UNIQUE,
    max_npcs    INTEGER     NOT NULL CHECK (max_npcs BETWEEN 1 AND 500),
    vehicles    BOOLEAN     NOT NULL DEFAULT FALSE,
    created_by  TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- An NPC is played by one token at most; those listed here are not run by the
-- service. `max_npcs` is enforced on insert, under a lock of the token's row.
CREATE TABLE gateway_token_npcs (
    npc_id      UUID        PRIMARY KEY REFERENCES npcs(id) ON DELETE CASCADE,
    token_id    UUID        NOT NULL REFERENCES gateway_tokens(id) ON DELETE CASCADE
);
CREATE INDEX gateway_token_npcs_token ON gateway_token_npcs (token_id);

WITH t AS (
    INSERT INTO gateway_tokens (label, key_hash, max_npcs, vehicles, created_by, created_at)
    SELECT 'npc ' || npc_id, key_hash, 1, vehicles, created_by, created_at FROM gateway_keys
    RETURNING id, key_hash
)
INSERT INTO gateway_token_npcs (npc_id, token_id)
SELECT k.npc_id, t.id FROM gateway_keys k JOIN t USING (key_hash);

DROP TABLE gateway_keys;
