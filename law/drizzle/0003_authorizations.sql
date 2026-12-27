ALTER TABLE "permits" RENAME TO "authorizations";--> statement-breakpoint
ALTER TABLE "authorizations" RENAME CONSTRAINT "permits_pkey" TO "authorizations_pkey";--> statement-breakpoint
ALTER INDEX "permits_holder_idx" RENAME TO "authorizations_holder_idx";--> statement-breakpoint
ALTER TABLE "authorizations" ALTER COLUMN "holder_id" DROP NOT NULL;--> statement-breakpoint
ALTER TABLE "authorizations" ADD COLUMN "holder_name" text;--> statement-breakpoint
ALTER TABLE "laws" ADD COLUMN "subjects" jsonb DEFAULT '["player"]'::jsonb NOT NULL;--> statement-breakpoint
-- What a citizen breaks was already paid by them: that law goes on bearing on them.
UPDATE "laws" SET "subjects" = '["player","npc"]'::jsonb WHERE "act" = 'damage';--> statement-breakpoint
UPDATE "laws" SET "exemptions" = (
  SELECT jsonb_agg(CASE WHEN e->>'type' = 'permit' THEN jsonb_set(e, '{type}', '"authorization"') ELSE e END ORDER BY n)
  FROM jsonb_array_elements("exemptions") WITH ORDINALITY AS x(e, n)
) WHERE "exemptions" @> '[{"type":"permit"}]'::jsonb;--> statement-breakpoint
ALTER TABLE "offences" ADD COLUMN "reward_due" bigint DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "offences" ADD COLUMN "reward_paid" bigint;
