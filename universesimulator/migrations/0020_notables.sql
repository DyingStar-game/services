-- Notables, genealogy, village funds and posts (reflexions 2026-12-10, phases 2 and 4).
-- A notable is not an NPC: an NPC is a Keycloak account and an Horizon session; a notable may be embodied
-- by one for a while (`population_embodiments`).

CREATE TABLE IF NOT EXISTS notables (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    -- Demographic ages (years of the engine's clock) rather than dates: the clock is not the wall clock.
    born_years DOUBLE PRECISION NOT NULL,
    died_years DOUBLE PRECISION,
    -- Identity for the look: every client draws the same person from this uuid (CharacterAppearance.from_uuid).
    appearance_uuid UUID NOT NULL DEFAULT gen_random_uuid(),
    traits JSONB NOT NULL DEFAULT '{}'::JSONB,
    -- Two parents at most; ancestors are read through them. NULL for the founders.
    parent_a UUID REFERENCES notables(id) ON DELETE SET NULL,
    parent_b UUID REFERENCES notables(id) ON DELETE SET NULL,
    -- Share of the village fund, in the fund's unit (not a separate account).
    wealth_share BIGINT NOT NULL DEFAULT 0 CHECK (wealth_share >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS notables_village_idx ON notables (village_id) WHERE died_years IS NULL;

-- One fund per village: the real economie account (holder kind `npc`, an uuid of its own) of the village's
-- inhabitants. `anonymous_share` is the part of everyone who is not a notable. Invariant checked at each step:
-- the sum of the notables' shares + `anonymous_share` = the fund's balance.
CREATE TABLE IF NOT EXISTS village_funds (
    village_id UUID PRIMARY KEY REFERENCES villages(id) ON DELETE CASCADE,
    holder_id UUID NOT NULL DEFAULT gen_random_uuid(),
    anonymous_share BIGINT NOT NULL DEFAULT 0 CHECK (anonymous_share >= 0),
    -- False while the fund is only a number (observation); true once it is a real account.
    real BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A transfer is a debit then a credit, each with its own idempotency key; an interrupted one is finished at the
-- next tick. `key` identifies the transfer (period + pair), so a step replayed does not double it.
CREATE TABLE IF NOT EXISTS fund_transfers (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    key TEXT NOT NULL UNIQUE,
    from_village UUID REFERENCES villages(id) ON DELETE SET NULL,
    to_village UUID REFERENCES villages(id) ON DELETE SET NULL,
    amount BIGINT NOT NULL CHECK (amount > 0),
    debited BOOLEAN NOT NULL DEFAULT FALSE,
    credited BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Posts (mayor, merchant...): a post is not inherited; it is vacant for a delay, then drawn among the adult notables.
CREATE TABLE IF NOT EXISTS village_posts (
    village_id UUID NOT NULL REFERENCES villages(id) ON DELETE CASCADE,
    post TEXT NOT NULL,
    holder UUID REFERENCES notables(id) ON DELETE SET NULL,
    vacant_since_years DOUBLE PRECISION,
    PRIMARY KEY (village_id, post)
);

-- Which notables are embodied by an NPC, and how far the embodiment is.
CREATE TABLE IF NOT EXISTS population_embodiments (
    notable_id UUID PRIMARY KEY REFERENCES notables(id) ON DELETE CASCADE,
    -- requested -> arriving -> embodied -> released
    state TEXT NOT NULL DEFAULT 'requested',
    npc_id UUID,
    arrival_village_id UUID REFERENCES villages(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT population_embodiments_state CHECK (state IN ('requested', 'arriving', 'embodied', 'released'))
);
