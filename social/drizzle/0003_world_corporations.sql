ALTER TABLE "corporations" DROP CONSTRAINT "corporations_ceo_id_player_profiles_player_id_fk";
--> statement-breakpoint
ALTER TABLE "corporations" ALTER COLUMN "ceo_id" DROP NOT NULL;--> statement-breakpoint
ALTER TABLE "corporations" ADD CONSTRAINT "corporations_ceo_id_player_profiles_player_id_fk" FOREIGN KEY ("ceo_id") REFERENCES "public"."player_profiles"("player_id") ON DELETE set null ON UPDATE no action;