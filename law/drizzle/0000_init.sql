CREATE TABLE "jurisdictions" (
	"place_id" uuid PRIMARY KEY NOT NULL,
	"name" text NOT NULL,
	"authority_id" uuid NOT NULL,
	"authority_name" text NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "laws" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"line_id" uuid NOT NULL,
	"version" integer DEFAULT 1 NOT NULL,
	"authority_id" uuid NOT NULL,
	"scope" jsonb NOT NULL,
	"act" text NOT NULL,
	"conditions" jsonb NOT NULL,
	"exemptions" jsonb NOT NULL,
	"detections" jsonb NOT NULL,
	"grace_minutes" integer NOT NULL,
	"steps" jsonb NOT NULL,
	"memory_days" integer NOT NULL,
	"enforced" boolean NOT NULL,
	"title" jsonb NOT NULL,
	"description" jsonb NOT NULL,
	"starts_at" timestamp with time zone NOT NULL,
	"ends_at" timestamp with time zone,
	"superseded_by" uuid,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"repealed_by" uuid,
	CONSTRAINT "laws_line_version_unique" UNIQUE("line_id","version")
);
--> statement-breakpoint
CREATE TABLE "offences" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"key" text NOT NULL,
	"law_id" uuid NOT NULL,
	"line_id" uuid NOT NULL,
	"authority_id" uuid NOT NULL,
	"place_id" uuid NOT NULL,
	"place_name" text NOT NULL,
	"act" text NOT NULL,
	"player_id" uuid NOT NULL,
	"detection" text NOT NULL,
	"object_id" uuid,
	"measures" jsonb NOT NULL,
	"repeat" integer NOT NULL,
	"enforced" boolean NOT NULL,
	"sanctions" jsonb NOT NULL,
	"fine_due" bigint NOT NULL,
	"occurred_at" timestamp with time zone NOT NULL,
	"due_at" timestamp with time zone NOT NULL,
	"status" text DEFAULT 'open' NOT NULL,
	"fine_planned" bigint,
	"fine_debited" bigint,
	"standing_lost" jsonb,
	"claimed_until" timestamp with time zone,
	"closed_at" timestamp with time zone,
	"pardoned_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "offences_key_line_unique" UNIQUE("key","line_id"),
	CONSTRAINT "offences_status_valid" CHECK ("offences"."status" in ('open','settled','observed','dropped','pardoned'))
);
--> statement-breakpoint
CREATE TABLE "permits" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"authority_id" uuid NOT NULL,
	"code" text NOT NULL,
	"holder_type" text NOT NULL,
	"holder_id" uuid NOT NULL,
	"note" text DEFAULT '' NOT NULL,
	"starts_at" timestamp with time zone NOT NULL,
	"ends_at" timestamp with time zone,
	"created_by" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"revoked_by" uuid
);
--> statement-breakpoint
ALTER TABLE "laws" ADD CONSTRAINT "laws_superseded_by_laws_id_fk" FOREIGN KEY ("superseded_by") REFERENCES "public"."laws"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "offences" ADD CONSTRAINT "offences_law_id_laws_id_fk" FOREIGN KEY ("law_id") REFERENCES "public"."laws"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "jurisdictions_authority_idx" ON "jurisdictions" USING btree ("authority_id");--> statement-breakpoint
CREATE INDEX "laws_authority_act_idx" ON "laws" USING btree ("authority_id","act");--> statement-breakpoint
CREATE INDEX "offences_player_idx" ON "offences" USING btree ("player_id","occurred_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "offences_line_idx" ON "offences" USING btree ("line_id","occurred_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "offences_due_idx" ON "offences" USING btree ("due_at") WHERE "offences"."status" = 'open';--> statement-breakpoint
CREATE INDEX "offences_object_idx" ON "offences" USING btree ("object_id") WHERE "offences"."status" = 'open';--> statement-breakpoint
CREATE INDEX "permits_holder_idx" ON "permits" USING btree ("holder_id","authority_id","code");