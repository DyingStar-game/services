/**
 * Applique les migrations SQL en attente de `./drizzle` (générées par `pnpm db:generate`).
 *
 * Lancé au démarrage du conteneur par `docker/entrypoint.sh`, à la place de `drizzle-kit migrate` :
 * l'image de prod n'embarque ni drizzle-kit ni npm. Le migrateur de drizzle-orm utilise la même
 * table de suivi (`drizzle.__drizzle_migrations`), donc une base déjà migrée par drizzle-kit est
 * vue à jour.
 */
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";

async function main() {
  const url = process.env.DATABASE_URL;
  if (!url) {
    throw new Error("DATABASE_URL must be set in environment variables");
  }

  const sql = postgres(url, { max: 1, onnotice: () => {} });
  try {
    await migrate(drizzle(sql), { migrationsFolder: "./drizzle" });
    console.log("✅ Database migrations up to date");
  } finally {
    await sql.end();
  }
}

main().catch((error) => {
  console.error("❌ Database migration failed:", error);
  process.exit(1);
});
