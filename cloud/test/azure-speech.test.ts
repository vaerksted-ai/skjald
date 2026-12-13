import { describe, expect, it } from "vitest";
import { mkdtemp, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { loadConfig } from "../src/config.js";
import { OpenRouter, linesFromAzure } from "../src/openrouter.js";

const base = { DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k" };
const azure = {
  default: { provider: "azure-speech", baseUrl: "https://skjald-eu.cognitiveservices.azure.com", model: "MAI-Transcribe-2.5", apiKeyEnv: "AZURE_SPEECH_KEY", costPerHourUsd: 0.1 },
};

describe("azure-speech route", () => {
  it("needs a base url and a key variable", () => {
    const bad = (r: object) => () => new OpenRouter(loadConfig({ ...base, TRANSCRIBE_ROUTES: JSON.stringify({ default: r }) }), fetch, { AZURE_SPEECH_KEY: "k" });
    expect(bad({ provider: "azure-speech", model: "m", apiKeyEnv: "AZURE_SPEECH_KEY" })).toThrow();
    expect(bad({ provider: "azure-speech", model: "m", baseUrl: "https://a.cognitiveservices.azure.com" })).toThrow();
  });

  it("posts the multipart request to the resource with the key header, and reads phrases", async () => {
    const seen: { url: string; headers: Record<string, string>; definition: any; audio: Blob }[] = [];
    const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
      const form = init!.body as FormData;
      seen.push({ url: String(url), headers: init!.headers as Record<string, string>, definition: JSON.parse(String(form.get("definition"))), audio: form.get("audio") as Blob });
      return Response.json({
        durationMilliseconds: 6000,
        combinedPhrases: [{ text: "hej verden og farvel" }],
        phrases: [
          { offsetMilliseconds: 40, durationMilliseconds: 2000, text: "hej verden", locale: "da-DK" },
          { offsetMilliseconds: 2500, durationMilliseconds: 1500, text: " og farvel ", locale: "da-DK" },
        ],
      });
    }) as typeof fetch;
    const or = new OpenRouter(loadConfig({ ...base, TRANSCRIBE_ROUTES: JSON.stringify(azure) }), fakeFetch, { AZURE_SPEECH_KEY: "secret-key" });
    const file = path.join(await mkdtemp(path.join(os.tmpdir(), "azure-")), "c.mp3");
    await writeFile(file, Buffer.from("audio"));

    const r = await or.transcribe(or.routes.pick(null), file, 36, "da", ["Skjald"]);

    expect(seen[0]!.url).toBe("https://skjald-eu.cognitiveservices.azure.com/speechtotext/transcriptions:transcribe?api-version=2025-10-15");
    expect(seen[0]!.headers["Ocp-Apim-Subscription-Key"]).toBe("secret-key");
    expect(seen[0]!.headers.Authorization).toBeUndefined();
    expect(seen[0]!.definition).toEqual({
      locales: ["da"],
      enhancedMode: { enabled: true, model: "MAI-Transcribe-2.5", modelOptions: { timestamps: "segment", transcribeStyle: "clean" } },
      phraseList: { phrases: ["Skjald"] },
    });
    expect(r.lines).toEqual([
      { start: 0.04, end: 2.04, speaker: null, text: "hej verden" },
      { start: 2.5, end: 4, speaker: null, text: "og farvel" },
    ]);
    expect(r.language).toBe("da");
    expect(r.costUsd).toBeCloseTo(0.001, 6); // 0.10 USD/hour x 36 s
  });

  it("falls back to one line from the combined text, and to nothing for an empty reply", () => {
    expect(linesFromAzure({ durationMilliseconds: 5000, combinedPhrases: [{ text: "hello" }] }, 30)).toEqual([{ start: 0, end: 5, speaker: null, text: "hello" }]);
    expect(linesFromAzure({}, 30)).toEqual([]);
  });
});
