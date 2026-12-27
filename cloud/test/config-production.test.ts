import { describe, expect, it } from "vitest";
import { DEFAULT_IP_HASH_SALT, loadConfig } from "../src/config.js";

// The minimum an environment needs; every other variable has a default.
const base = { DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "or-key", API_KEYS: "skjald:k" };

describe("IP_HASH_SALT in production", () => {
  it("is refused when it is the public default", () => {
    expect(() => loadConfig({ ...base, NODE_ENV: "production" })).toThrow(/IP_HASH_SALT/);
    expect(() => loadConfig({ ...base, NODE_ENV: "production", IP_HASH_SALT: DEFAULT_IP_HASH_SALT })).toThrow(/IP_HASH_SALT/);
  });

  it("is accepted once it is set to something private", () => {
    const cfg = loadConfig({ ...base, NODE_ENV: "production", IP_HASH_SALT: "a-private-random-value" });
    expect(cfg.IP_HASH_SALT).toBe("a-private-random-value");
  });

  it("keeps the default on a laptop and on staging", () => {
    expect(loadConfig({ ...base, NODE_ENV: "development" }).IP_HASH_SALT).toBe(DEFAULT_IP_HASH_SALT);
    expect(loadConfig({ ...base, NODE_ENV: "staging" }).IP_HASH_SALT).toBe(DEFAULT_IP_HASH_SALT);
  });
});
