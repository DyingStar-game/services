CREATE TABLE "corporation_radio_channel_ranks" (
	"channel_id" uuid NOT NULL,
	"rank_id" integer NOT NULL,
	"can_speak" boolean DEFAULT true NOT NULL,
	CONSTRAINT "corporation_radio_channel_ranks_channel_id_rank_id_pk" PRIMARY KEY("channel_id","rank_id")
);
--> statement-breakpoint
CREATE TABLE "corporation_radio_channels" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"corporation_id" uuid NOT NULL,
	"name" text NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "corporation_radio_channels_name_unique" UNIQUE("corporation_id","name")
);
--> statement-breakpoint
ALTER TABLE "corporation_radio_channel_ranks" ADD CONSTRAINT "corporation_radio_channel_ranks_channel_id_corporation_radio_channels_id_fk" FOREIGN KEY ("channel_id") REFERENCES "public"."corporation_radio_channels"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "corporation_radio_channel_ranks" ADD CONSTRAINT "corporation_radio_channel_ranks_rank_id_corporation_ranks_id_fk" FOREIGN KEY ("rank_id") REFERENCES "public"."corporation_ranks"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "corporation_radio_channels" ADD CONSTRAINT "corporation_radio_channels_corporation_id_corporations_id_fk" FOREIGN KEY ("corporation_id") REFERENCES "public"."corporations"("id") ON DELETE cascade ON UPDATE no action;