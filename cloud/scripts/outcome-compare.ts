// Runs the same transcript through two Bedrock EU profiles and prints both outcomes side by side, for the Danish sample check
// before switching OUTCOME_BEDROCK_MODEL_ID. Needs BEDROCK_API_KEY (and optionally BEDROCK_REGION). Costs a few cents per run.
//
//   BEDROCK_API_KEY=... pnpm exec tsx scripts/outcome-compare.ts transcript.txt \
//     eu.anthropic.claude-sonnet-4-5-20250929-v1:0 eu.anthropic.claude-sonnet-5-5 [da]
//
// transcript: a .json array of {start,end,speaker,text} lines, or plain text (one line per utterance).
import { readFile } from "node:fs/promises";
import { loadConfig } from "../src/config.js";
import { OpenRouter } from "../src/openrouter.js";
import { writeOutcome } from "../src/outcome.js";
import type { ResultLine } from "../src/types.js";

const [file, modelA, modelB, language] = process.argv.slice(2);
if (!file || !modelA || !modelB) {
  console.error("usage: outcome-compare.ts <transcript.json|txt> <profile A> <profile B> [language]");
  process.exit(2);
}
const raw = await readFile(file, "utf8");
const lines: ResultLine[] = file.endsWith(".json")
  ? JSON.parse(raw)
  : raw.split("\n").filter((t) => t.trim()).map((text, i) => ({ start: i * 10, end: i * 10 + 10, speaker: null, text: text.trim() }));

for (const model of [modelA, modelB]) {
  const cfg = loadConfig({ DATABASE_URL: "x", OPENROUTER_API_KEY: "x", API_KEYS: "cmp:k", ...process.env, OUTCOME_BEDROCK_MODEL_ID: model });
  const { outcome } = await writeOutcome(new OpenRouter(cfg), lines, language);
  console.log(`\n===== ${model} =====\n${JSON.stringify(outcome, null, 2)}`);
}
