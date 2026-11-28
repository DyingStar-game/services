-- The house token: the client the project runs in the cluster. It plays every
-- enabled NPC no player's token holds; while it exists the service runs none.
-- Its key may be set by the service at start (GATEWAY_HOUSE_KEY).
ALTER TABLE gateway_tokens ADD COLUMN house BOOLEAN NOT NULL DEFAULT FALSE;
CREATE UNIQUE INDEX gateway_tokens_one_house ON gateway_tokens (house) WHERE house;
