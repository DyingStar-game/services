-- Where an admin sends a player or an NPC that is in the game: the game server takes the order and
-- moves the body. One order a player, the last one; untaken, it is dead after a minute.
CREATE TABLE IF NOT EXISTS player_moves (
    player_id UUID PRIMARY KEY,
    -- The planet's name in the game (its `planet_name`), and the direction from its centre.
    planet TEXT NOT NULL,
    x DOUBLE PRECISION NOT NULL,
    y DOUBLE PRECISION NOT NULL,
    z DOUBLE PRECISION NOT NULL,
    ordered_by TEXT NOT NULL,
    ordered_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
