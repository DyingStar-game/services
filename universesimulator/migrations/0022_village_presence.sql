-- Villages where the game server says players are (reflexions 2026-12-10, phase 3): `PUT /api/internal/population/presence`
-- every minute. Read by whatever scales its work to the places that are watched (rotating notables, later).
CREATE TABLE IF NOT EXISTS village_presence (
    village_id UUID PRIMARY KEY REFERENCES villages(id) ON DELETE CASCADE,
    players INT NOT NULL CHECK (players >= 0),
    seen_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
