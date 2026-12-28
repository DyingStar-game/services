CREATE TABLE "player_acquaintances" (
	"player_id" uuid NOT NULL,
	"person" varchar(80) NOT NULL,
	"name" varchar(64) NOT NULL,
	"met_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "player_acquaintances_player_id_person_pk" PRIMARY KEY("player_id","person")
);
--> statement-breakpoint
ALTER TABLE "player_acquaintances" ADD CONSTRAINT "player_acquaintances_player_id_player_profiles_player_id_fk" FOREIGN KEY ("player_id") REFERENCES "public"."player_profiles"("player_id") ON DELETE cascade ON UPDATE no action;