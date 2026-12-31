-- The road of the game each route follows (ADR 0025), from its first village to its second:
-- its length, and `lat, lon, lat, lon…` in degrees. NULL: no road joins them.
ALTER TABLE travel_routes ADD COLUMN road_m DOUBLE PRECISION, ADD COLUMN road_line DOUBLE PRECISION[];

-- What the roads were last worked out from (the ground, the villages, the routes): worked out again
-- when it changes. NULL: never, nothing is known of the roads.
ALTER TABLE federations ADD COLUMN roads_key TEXT;
