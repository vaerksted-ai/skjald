import { describe, expect, it } from "vitest";
import { loadConfig } from "../src/config.js";
import { OpenRouter } from "../src/openrouter.js";
import { writeOutcome } from "../src/outcome.js";

const base = { DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "or-key", API_KEYS: "skjald:k" };
const bedrock = { ...base, OUTCOME_BEDROCK_MODEL_ID: "eu.anthropic.claude-sonnet-5-5", BEDROCK_API_KEY: "bedrock-key" };
const outcomeJson = JSON.stringify({ sections: [{ heading: "Plan", items: [{ t: 3, text: "Ship Friday." }] }], decisions: [], actions: [] });

describe("Bedrock write-up", () => {
  it("is off by default: the write-up still goes to OpenRouter", async () => {
    const urls: string[] = [];
    const fakeFetch = (async (url: string | URL | Request) => {
      urls.push(String(url));
      return Response.json({ choices: [{ message: { content: outcomeJson } }], usage: { cost: 0.01 } });
    }) as typeof fetch;
    const or = new OpenRouter(loadConfig(base), fakeFetch);
    await or.chat("sys", "user");
    expect(urls).toEqual(["https://openrouter.ai/api/v1/chat/completions"]);
  });

  it("sends the Converse request to the EU region with the key as bearer token and reads text and cost", async () => {
    const seen: { url: string; headers: Record<string, string>; body: any }[] = [];
    const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
      seen.push({ url: String(url), headers: init!.headers as Record<string, string>, body: JSON.parse(String(init!.body)) });
      return Response.json({ output: { message: { role: "assistant", content: [{ text: outcomeJson }] } }, usage: { inputTokens: 2000, outputTokens: 500 } });
    }) as typeof fetch;
    const or = new OpenRouter(loadConfig({ ...bedrock, BEDROCK_PRICE_IN_PER_MTOK_USD: "3", BEDROCK_PRICE_OUT_PER_MTOK_USD: "15" }), fakeFetch);

    const r = await writeOutcome(or, [{ start: 3, end: 5, speaker: null, text: "We ship Friday" }], "en", "anthropic/claude-sonnet-4.5");

    expect(seen).toHaveLength(1);
    expect(seen[0]!.url).toBe("https://bedrock-runtime.eu-central-1.amazonaws.com/model/eu.anthropic.claude-sonnet-5-5/converse");
    expect(seen[0]!.headers.Authorization).toBe("Bearer bedrock-key");
    expect(seen[0]!.body.system[0].text).toContain("You write the outcome of a meeting");
    expect(seen[0]!.body.messages).toEqual([{ role: "user", content: [{ text: expect.stringContaining("We ship Friday") }] }]);
    expect(seen[0]!.body.model).toBeUndefined(); // the OpenRouter model name is not forwarded
    expect(r.outcome.sections?.[0]?.items[0]?.text).toBe("Ship Friday.");
    expect(r.costUsd).toBeCloseTo((2000 * 3 + 500 * 15) / 1e6, 10);
  });

  it("does not fall back to OpenRouter when Bedrock fails", async () => {
    const urls: string[] = [];
    const fakeFetch = (async (url: string | URL | Request) => {
      urls.push(String(url));
      return new Response("denied", { status: 403 });
    }) as typeof fetch;
    const or = new OpenRouter(loadConfig(bedrock), fakeFetch);
    await expect(or.chat("sys", "user")).rejects.toThrow(/403/);
    expect(urls.every((u) => u.includes("bedrock-runtime.eu-central-1.amazonaws.com"))).toBe(true);
  });

  it("refuses the global profile, a non-EU region, and a missing key", () => {
    expect(() => loadConfig({ ...bedrock, OUTCOME_BEDROCK_MODEL_ID: "global.anthropic.claude-sonnet-5-5" })).toThrow();
    expect(() => loadConfig({ ...bedrock, OUTCOME_BEDROCK_MODEL_ID: "us.anthropic.claude-sonnet-5-5" })).toThrow();
    expect(() => loadConfig({ ...bedrock, BEDROCK_REGION: "us-east-1" })).toThrow();
    expect(() => new OpenRouter(loadConfig({ ...base, OUTCOME_BEDROCK_MODEL_ID: "eu.anthropic.claude-sonnet-5-5" }))).toThrow(/BEDROCK_API_KEY/);
  });

  it("treats empty values (compose passes them) as off", async () => {
    const cfg = loadConfig({ ...base, OUTCOME_BEDROCK_MODEL_ID: "", BEDROCK_API_KEY: "" });
    expect(cfg.OUTCOME_BEDROCK_MODEL_ID).toBeUndefined();
    expect(() => new OpenRouter(cfg)).not.toThrow();
  });
});
