-- The cluster client's token (`provisioned`) holds the project's own NPCs: those the
-- service played before it, and one per notable of universesimulator. A player's token
-- keeps its limit of 500.
ALTER TABLE gateway_tokens DROP CONSTRAINT gateway_tokens_max_npcs_check;
ALTER TABLE gateway_tokens ADD CONSTRAINT gateway_tokens_max_npcs_check
    CHECK (max_npcs BETWEEN 1 AND CASE WHEN provisioned THEN 5000 ELSE 500 END);

-- Left alone if somebody lowered it.
UPDATE gateway_tokens SET max_npcs = 5000 WHERE provisioned AND max_npcs = 500;
