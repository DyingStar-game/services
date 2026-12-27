CREATE TABLE "jurisdictions" (
	"place_id" uuid PRIMARY KEY NOT NULL,
	"authority_id" uuid NOT NULL,
	"name" text NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "laws" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"line_id" uuid NOT NULL,
	"version" integer DEFAULT 1 NOT NULL,
	"authority_id" uuid NOT NULL,
	"place_id" uuid,
	"kind" text NOT NULL,
	"detections" jsonb NOT NULL,
	"grace_minutes" integer DEFAULT 0 NOT NULL,
	"sanctions" jsonb NOT NULL,
	"title" jsonb NOT NULL,
	"description" jsonb NOT NULL,
	"starts_at" timestamp with time zone NOT NULL,
	"ends_at" timestamp with time zone,
	"superseded_by" uuid,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"repealed_by" uuid,
	CONSTRAINT "laws_line_version_unique" UNIQUE("line_id","version"),
	CONSTRAINT "laws_grace_positive" CHECK ("laws"."grace_minutes" >= 0)
);
--> statement-breakpoint
CREATE TABLE "offences" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"key" text NOT NULL,
	"law_id" uuid NOT NULL,
	"authority_id" uuid NOT NULL,
	"place_id" uuid NOT NULL,
	"kind" text NOT NULL,
	"player_id" uuid NOT NULL,
	"detection" text NOT NULL,
	"object_id" uuid,
	"sanctions" jsonb NOT NULL,
	"cost" bigint DEFAULT 0 NOT NULL,
	"details" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"occurred_at" timestamp with time zone NOT NULL,
	"due_at" timestamp with time zone NOT NULL,
	"status" text DEFAULT 'open' NOT NULL,
	"fine_planned" bigint,
	"fine_debited" bigint,
	"standing_lost" integer,
	"claimed_until" timestamp with time zone,
	"closed_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "offences_key_unique" UNIQUE("key"),
	CONSTRAINT "offences_status_valid" CHECK ("offences"."status" in ('open','settled','dropped'))
);
--> statement-breakpoint
ALTER TABLE "laws" ADD CONSTRAINT "laws_superseded_by_laws_id_fk" FOREIGN KEY ("superseded_by") REFERENCES "public"."laws"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "offences" ADD CONSTRAINT "offences_law_id_laws_id_fk" FOREIGN KEY ("law_id") REFERENCES "public"."laws"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "laws_authority_kind_idx" ON "laws" USING btree ("authority_id","kind");--> statement-breakpoint
CREATE INDEX "offences_player_idx" ON "offences" USING btree ("player_id","occurred_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "offences_due_idx" ON "offences" USING btree ("due_at") WHERE "offences"."status" = 'open';--> statement-breakpoint
CREATE INDEX "offences_object_idx" ON "offences" USING btree ("object_id") WHERE "offences"."status" = 'open';