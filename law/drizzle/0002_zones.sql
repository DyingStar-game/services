CREATE TABLE "zones" (
	"id" uuid PRIMARY KEY NOT NULL,
	"owner_id" uuid NOT NULL,
	"name" text NOT NULL,
	"scene" text NOT NULL,
	"x" double precision NOT NULL,
	"y" double precision NOT NULL,
	"z" double precision NOT NULL,
	"radius_m" double precision NOT NULL,
	"object_id" uuid,
	"drawn" boolean NOT NULL
);
