-- NPCs are declared by the clients that play them (`docs/NPC_GATEWAY.md`):
-- each belongs to one token, within its limit, and its client decides when
-- it plays. A token is just a token: the one whose key the service sets at
-- start (the client the project runs in the cluster) plays its own NPCs, as
-- any other, with the same view of the world.

ALTER TABLE gateway_tokens RENAME COLUMN house TO provisioned;
ALTER INDEX gateway_tokens_one_house RENAME TO gateway_tokens_one_provisioned;
UPDATE gateway_tokens SET label = 'cluster' WHERE provisioned AND label = 'house';

-- The NPCs nobody held were the house token's: now its own.
INSERT INTO gateway_token_npcs (npc_id, token_id)
SELECT n.id, t.id FROM npcs n CROSS JOIN gateway_tokens t
 WHERE t.provisioned AND NOT EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = n.id);

ALTER TABLE npcs DROP COLUMN enabled;
