-- Long-term memory of the LLM harness (src/llm/memory.rs): short notes an NPC
-- writes about what it learned. Read back by recency/importance, no vectors.
CREATE TABLE npc_memories (
    id           BIGSERIAL   PRIMARY KEY,
    npc_id       UUID        NOT NULL REFERENCES npcs(id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Player the note is about (Horizon uuid); NULL = general knowledge.
    subject_uuid TEXT,
    subject_name TEXT,
    note         TEXT        NOT NULL CHECK (char_length(note) BETWEEN 1 AND 400),
    importance   SMALLINT    NOT NULL DEFAULT 2 CHECK (importance BETWEEN 1 AND 5)
);
CREATE INDEX npc_memories_npc_subject ON npc_memories (npc_id, subject_uuid, created_at DESC);
