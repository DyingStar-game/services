-- Who offers a mission written by hand, and pays for it from its own purse (ADR 0032).
ALTER TABLE written_missions ADD COLUMN issuer_id UUID;
ALTER TABLE written_missions ADD COLUMN issuer_type TEXT NOT NULL DEFAULT 'politics';
ALTER TABLE written_missions ADD COLUMN issuer_name TEXT NOT NULL DEFAULT '';
UPDATE written_missions w SET issuer_id = f.political_entity_id, issuer_name = f.name
    FROM villages v JOIN federations f ON f.id = v.federation_id WHERE v.id = w.village_id;
ALTER TABLE written_missions ALTER COLUMN issuer_id SET NOT NULL;
ALTER TABLE written_missions ALTER COLUMN issuer_type DROP DEFAULT;
ALTER TABLE written_missions ALTER COLUMN issuer_name DROP DEFAULT;
