-- A mission written by hand has steps (ADR 0032): go, bring a good, carry one from a warehouse to another.
ALTER TABLE written_missions ADD COLUMN steps JSONB;
UPDATE written_missions SET steps = jsonb_build_array(jsonb_build_object('kind', 'visit', 'villageId', village_id));
ALTER TABLE written_missions ALTER COLUMN steps SET NOT NULL;
-- Nobody can do it any more: done, or cancelled.
ALTER TABLE written_missions ADD COLUMN closed_at TIMESTAMPTZ;

-- The goods its transports are to take off a warehouse, for no other mission to count on them.
CREATE TABLE written_takes (
    mission_id   UUID   NOT NULL REFERENCES written_missions (mission_id) ON DELETE CASCADE,
    step         INT    NOT NULL,
    warehouse_id UUID   NOT NULL REFERENCES warehouses (id) ON DELETE CASCADE,
    resource_id  UUID   NOT NULL REFERENCES resources (id) ON DELETE CASCADE,
    quantity     BIGINT NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (mission_id, step)
);
CREATE INDEX written_takes_by_warehouse ON written_takes (warehouse_id, resource_id);
