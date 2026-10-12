import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createPool, type Pool } from "../src/db.js";

// Port 54390: the other test files use 54330/54331/54351/54377/54380.
let pg: EmbeddedPostgres;
let pool: Pool;

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-pool-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54390, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  pool = createPool("postgres://t:t@localhost:54390/t");
}, 120_000);

afterAll(async () => {
  await pool?.end().catch(() => {});
  await pg?.stop().catch(() => {});
});

describe("the connection pool", () => {
  it("survives the server dropping its idle connections", async () => {
    // Two idle connections, so there is something for the server to drop.
    await Promise.all([pool.query("select 1"), pool.query("select 2")]);
    // What a database restart or failover does to idle clients: each gets a 57P01 'error' event.
    // Without a pool 'error' listener that is an uncaught exception (vitest reports it as an
    // unhandled error and fails the run); in production it would kill the service.
    const admin = createPool("postgres://t:t@localhost:54390/t");
    const { rowCount } = await admin.query(
      "select pg_terminate_backend(pid) from pg_stat_activity where datname = 't' and pid <> pg_backend_pid() and application_name = ''",
    );
    await admin.end();
    expect(rowCount).toBeGreaterThan(0);
    await new Promise((r) => setTimeout(r, 300));
    // The pool discarded the dead connections and opens a fresh one.
    const { rows } = await pool.query("select 42 as n");
    expect(rows[0].n).toBe(42);
  }, 60_000);
});
