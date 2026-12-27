-- Economy of the crowd (reflexions 2026-12-27), in observation: what a village's fund received and gave back, beside
-- the fund itself (`anonymous_share`). Figures only, no economie account. Written only where `crowd_economy` is 1.
-- Coupons are not money: they pay the sovereign power's own services and are never part of the fund.
ALTER TABLE village_funds
    ADD COLUMN IF NOT EXISTS coupons BIGINT NOT NULL DEFAULT 0 CHECK (coupons >= 0),
    ADD COLUMN IF NOT EXISTS wages_paid BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS spent BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS imported BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS coupons_issued BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS coupons_spent BIGINT NOT NULL DEFAULT 0,
    -- At the last step, 0..1: the share of its work the village could do; the share of their lodging those paid by the task
    -- could not pay.
    ADD COLUMN IF NOT EXISTS activity DOUBLE PRECISION NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS hardship DOUBLE PRECISION NOT NULL DEFAULT 0;
