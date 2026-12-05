-- A token is open by default: its NPCs may drive vehicles and use every game
-- service; an admin blocks what a client should not do.
ALTER TABLE gateway_tokens ALTER COLUMN vehicles SET DEFAULT TRUE;
ALTER TABLE gateway_tokens
    ALTER COLUMN services SET DEFAULT
    '{"social": "write", "economie": "write", "inventory": "write", "market": "write", "mission": "write"}'::jsonb;
