// A throwaway Postgres on :54351 for the evaluation harness (the shared dev-db.mjs port 54340 is used by other work): `node scripts/eval/eval-db.mjs`.
// Matches DATABASE_URL=postgres://t:t@localhost:54351/skjald. Data is deleted when it stops.
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-eval-pg-"));
const pg = new EmbeddedPostgres({ databaseDir: dir, user: "t", password: "t", port: Number(process.env.EVAL_DB_PORT ?? 54351), persistent: false });
await pg.initialise();
await pg.start();
await pg.createDatabase("skjald");
console.log(`READY postgres://t:t@localhost:${process.env.EVAL_DB_PORT ?? 54351}/skjald`);
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, async () => (await pg.stop(), process.exit(0)));
setInterval(() => {}, 1 << 30);
