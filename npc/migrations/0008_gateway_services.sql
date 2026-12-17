-- What each gateway token lets its NPCs do with the game's services (Social,
-- Économie, Inventaire, Marché, Missions): {"social": "read" | "write", ...}.
ALTER TABLE gateway_tokens ADD COLUMN services JSONB NOT NULL DEFAULT '{}'::jsonb;
UPDATE gateway_tokens
   SET services = '{"social": "write", "economie": "write", "inventory": "write", "market": "write", "mission": "write"}'
 WHERE house;
