CREATE TABLE "powers" (
	"id" uuid PRIMARY KEY NOT NULL,
	"name" text NOT NULL,
	"level" text NOT NULL,
	"parent_id" uuid
);
--> statement-breakpoint
ALTER TABLE "jurisdictions" ADD COLUMN "local_id" uuid;