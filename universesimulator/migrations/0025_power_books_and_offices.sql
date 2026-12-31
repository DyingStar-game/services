-- The power's side of the crowd's economy (reflexions 2026-12-27): what it brought by convoy for the work players did not
-- supply, at the base price, bought off the planet. With it every credit has a payer and a payee.
ALTER TABLE village_funds ADD COLUMN IF NOT EXISTS convoys BIGINT NOT NULL DEFAULT 0;
-- The offices of a village that its citizens hold (« Second », « Greffier »), as its world file names them.
ALTER TABLE federations ADD COLUMN IF NOT EXISTS citizen_offices TEXT[] NOT NULL DEFAULT '{}';
