-- What players did is read by its date, and by who did it (ADR 0030).
CREATE INDEX IF NOT EXISTS warehouse_sales_at ON warehouse_sales (created_at DESC);
CREATE INDEX IF NOT EXISTS warehouse_deliveries_at ON warehouse_deliveries (created_at DESC) WHERE deliverer_type = 'player';
CREATE INDEX IF NOT EXISTS damage_reports_at ON damage_reports (reported_at DESC);
CREATE INDEX IF NOT EXISTS damage_reports_culprit ON damage_reports (culprit_id, reported_at DESC);
CREATE INDEX IF NOT EXISTS damage_reports_repairer ON damage_reports (repaired_by, closed_at DESC) WHERE closed_as = 'repaired';
