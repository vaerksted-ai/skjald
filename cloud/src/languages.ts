// Whisper-style APIs report the detected language as an English name ("danish"); others as a
// code ("da"). Routes are keyed by ISO 639-1 code, so normalise to that.
const NAMES: Record<string, string> = {
  danish: "da", english: "en", german: "de", swedish: "sv", norwegian: "no", finnish: "fi", icelandic: "is",
  dutch: "nl", french: "fr", spanish: "es", italian: "it", portuguese: "pt", polish: "pl", russian: "ru",
  ukrainian: "uk", turkish: "tr", arabic: "ar", hindi: "hi", japanese: "ja", korean: "ko", chinese: "zh",
};

export function normalizeLanguage(raw: string | undefined | null): string | null {
  if (!raw) return null;
  const s = raw.trim().toLowerCase();
  if (NAMES[s]) return NAMES[s];
  // "da", "da-DK", "nb" (Bokmål) -> "no": Whisper has one Norwegian.
  const code = s.split(/[-_]/)[0]!;
  if (code === "nb" || code === "nn") return "no";
  return /^[a-z]{2,3}$/.test(code) ? code : null;
}
