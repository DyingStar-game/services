-- An NPC with a gateway key is played by its owner's client: the gateway holds
-- its game session and token, the client only sends actions. The key opens the
-- gateway and nothing else; only its SHA-256 is kept.
CREATE TABLE gateway_keys (
    npc_id      UUID        PRIMARY KEY REFERENCES npcs(id) ON DELETE CASCADE,
    key_hash    BYTEA       NOT NULL UNIQUE,
    created_by  TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
