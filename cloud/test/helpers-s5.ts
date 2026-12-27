import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { OpenAPIHono } from "@hono/zod-openapi";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import type { Ctx, Env } from "../src/context.js";

export const S5_PORT = 54405;

export async function startDb(): Promise<{ pg: EmbeddedPostgres; pool: Pool; cfg: Config }> {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-s5-"));
  const pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: S5_PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  const cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${S5_PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:static-key",
    DATA_DIR: path.join(dir, "data"),
    OUTCOME_REWRITES_PER_DAY: "3",
    MAX_OUTCOME_WORDS: "50",
  });
  const pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  return { pg, pool, cfg };
}

/** A bare app for the S5 routes. `x-test-account` stands in for the auth middleware's accountId (absent: a static key). */
export function bareApp(register: (app: OpenAPIHono<Env>, ctx: Ctx) => void, pool: Pool, cfg: Config, now: () => Date = () => new Date()) {
  const app = new OpenAPIHono<Env>();
  app.use("*", async (c, next) => {
    const a = c.req.header("x-test-account");
    if (a) c.set("accountId", a);
    await next();
  });
  register(app, { pool, cfg, now, apple: null });
  return app;
}

/** An account with an Apple identity: the trial (27,000 words, once) is for Sign in with Apple accounts only, and these tests need one. */
export async function newAccount(pool: Pool): Promise<string> {
  const { rows } = await pool.query("INSERT INTO accounts (apple_sub) VALUES (gen_random_uuid()::text) RETURNING id");
  return rows[0].id;
}
