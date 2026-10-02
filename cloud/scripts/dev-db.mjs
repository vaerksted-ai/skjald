// Throwaway Postgres for local development when Docker is not around: `node scripts/dev-db.mjs`.
// Matches DATABASE_URL=postgres://t:t@localhost:54340/skjald. Data is deleted when it stops.
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-dev-pg-"));
const pg = new EmbeddedPostgres({ databaseDir: dir, user: "t", password: "t", port: 54340, persistent: false });
await pg.initialise();
await pg.start();
await pg.createDatabase("skjald");
console.log("READY postgres://t:t@localhost:54340/skjald");
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, async () => (await pg.stop(), process.exit(0)));
setInterval(() => {}, 1 << 30);
