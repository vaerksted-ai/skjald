/**
 * The Ask bar's wording and the typewriter's arithmetic (design handoff v5, "Ask"),
 * kept free of React so they can be tested on their own.
 */

/** The answer is typed 2 characters every 18 ms. */
export const TYPE_CHARS = 2;
export const TYPE_MS = 18;

/** The part of `text` shown after `ticks` steps; never cuts a surrogate pair in half. */
export function typewriterSlice(text: string, ticks: number): string {
  const end = Math.max(0, ticks) * TYPE_CHARS;
  if (end >= text.length) return text;
  const code = end > 0 ? text.charCodeAt(end - 1) : 0;
  const splitsPair = code >= 0xd800 && code <= 0xdbff;
  return text.slice(0, splitsPair ? end + 1 : end);
}

/** Steps until `text` is fully shown. */
export function typewriterSteps(text: string): number {
  return Math.ceil(text.length / TYPE_CHARS);
}

/** The field's placeholder: it changes once there is an answer on screen. */
export function askPlaceholder(hasAnswer: boolean, allSessions = false): string {
  if (hasAnswer) return 'Ask something else';
  return allSessions ? 'Ask all your meetings anything' : 'Ask this meeting anything';
}

const CLOUD_PROVIDERS: Record<string, string> = {
  claude: 'Claude',
  groq: 'Groq',
  openrouter: 'OpenRouter',
  openai: 'OpenAI',
  'custom-openai': 'your OpenAI-compatible server',
};

/**
 * What to tell the person when the question goes to a cloud provider: Ask answers
 * with the model configured for outcomes, and the question and the lines it reads
 * are sent to it. Null for the on-device models (Built-in AI, Ollama) and when the
 * configuration is not known.
 */
export function askDisclosure(provider: string | null | undefined, device: string): string | null {
  if (!provider) return null;
  const name = CLOUD_PROVIDERS[provider];
  if (!name) return null;
  return `${name} answers this. Your question and the lines it reads leave this ${device}.`;
}
