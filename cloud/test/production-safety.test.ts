import { describe, expect, it } from "vitest";
import { assertProductionSafe, loadConfig } from "../src/config.js";
import { Routes } from "../src/routes.js";

const base = { DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "k", API_KEYS: "a:b", NODE_ENV: "production" };
const good = {
  ...base,
  IP_HASH_SALT: "0123456789abcdef0123456789abcdef",
  OUTCOME_BEDROCK_MODEL_ID: "eu.anthropic.claude-sonnet-5-5",
  BEDROCK_API_KEY: "b",
  TRANSCRIBE_ROUTES: JSON.stringify({ default: { provider: "azure-speech", model: "mai", baseUrl: "https://r.cognitiveservices.azure.com", apiKeyEnv: "AZ" } }),
  AZ: "key",
};
// loadConfig itself throws on the default salt when NODE_ENV is exactly "production" (config-production.test.ts). Load with the env
// as development here and put the real NODE_ENV back, so these tests reach assertProductionSafe's own salt, spelling and EU checks.
const check = (env: Record<string, string>) => {
  const cfg = { ...loadConfig({ ...env, NODE_ENV: "development" }), NODE_ENV: env.NODE_ENV };
  return assertProductionSafe(cfg, new Routes(cfg, env).providers());
};

describe("assertProductionSafe", () => {
  it("passes with an EU speech route, Bedrock eu. and a real salt", () => {
    expect(check(good)).toEqual({ errors: [], warnings: [] });
  });
  it("is silent outside production", () => {
    expect(check({ ...base, NODE_ENV: "staging" }).errors).toEqual([]);
  });
  it("refuses OpenRouter speech to text (the default route when TRANSCRIBE_ROUTES is unset)", () => {
    const r = check({ ...good, TRANSCRIBE_ROUTES: "" });
    expect(r.errors.join()).toMatch(/OpenRouter/);
  });
  it("refuses an OpenRouter route for one language", () => {
    const routes = JSON.stringify({ default: { provider: "azure-speech", model: "m", baseUrl: "https://r.x", apiKeyEnv: "AZ" }, da: { provider: "openrouter", model: "m" } });
    expect(check({ ...good, TRANSCRIBE_ROUTES: routes }).errors.join()).toMatch(/OpenRouter/);
  });
  it("refuses a write-up without Bedrock eu.", () => {
    expect(check({ ...good, OUTCOME_BEDROCK_MODEL_ID: "" }).errors.join()).toMatch(/OUTCOME_BEDROCK_MODEL_ID/);
  });
  it("rejects a non-eu. Bedrock id at config load", () => {
    expect(() => loadConfig({ ...good, OUTCOME_BEDROCK_MODEL_ID: "global.anthropic.claude-sonnet-5-5" })).toThrow();
  });
  it("refuses the default, empty or short IP_HASH_SALT", () => {
    for (const salt of [undefined, "", "skjald-cloud", "short", " ".repeat(20), "  skjald-cloud  "]) {
      const env: Record<string, string> = { ...good };
      if (salt === undefined) delete env.IP_HASH_SALT; else env.IP_HASH_SALT = salt;
      expect(check(env).errors.join()).toMatch(/IP_HASH_SALT/);
    }
  });
  it("checks NODE_ENV spelled Production or with spaces, and any unknown value", () => {
    for (const v of ["Production", " production ", "PRODUCTION", "prod", ""]) {
      expect(check({ ...good, NODE_ENV: v, OUTCOME_BEDROCK_MODEL_ID: "" }).errors.join(), JSON.stringify(v)).toMatch(/OUTCOME_BEDROCK_MODEL_ID/);
    }
  });
  it("stays silent for development, test and staging in any case", () => {
    for (const v of ["development", "test", "Staging", " STAGING "]) {
      expect(check({ ...base, NODE_ENV: v }).errors, v).toEqual([]);
    }
  });
  it("ALLOW_NON_EU_PROCESSING=1 downgrades the EU checks to warnings but never the salt", () => {
    const r = check({ ...base, ALLOW_NON_EU_PROCESSING: "1", IP_HASH_SALT: "skjald-cloud" });
    expect(r.warnings.length).toBe(2);
    expect(r.errors.length).toBe(1);
  });
});
