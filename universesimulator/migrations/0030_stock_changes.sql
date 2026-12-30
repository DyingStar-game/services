-- The history of the stocks keeps their changes only (ADR 0031): of the lines written so far, those
-- that repeat the one before say nothing.
DELETE FROM stock_history WHERE id IN (
    SELECT id FROM (
        SELECT id, (quantity, held) IS NOT DISTINCT FROM (lag(quantity) OVER own, lag(held) OVER own) AS same
        FROM stock_history WINDOW own AS (PARTITION BY warehouse_id, resource_id ORDER BY tick_at)) l
    WHERE same);

-- Written in the order of time: a tiny index finds what is to be forgotten.
CREATE INDEX stock_history_age_idx ON stock_history USING brin (tick_at);
