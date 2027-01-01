-- What the game servers say of the world they hold, for the admin map: the part of it each one
-- simulates, and the caves dug in it.
CREATE TABLE IF NOT EXISTS game_servers (
    name TEXT PRIMARY KEY,
    players INTEGER NOT NULL,
    zones JSONB NOT NULL,
    seen_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS caves (
    planet TEXT NOT NULL,
    id TEXT NOT NULL,
    plan JSONB NOT NULL,
    seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (planet, id)
);
