/**
 * The outcome language of a take that is about to be saved, resolved the way
 * `resolveSummaryLanguage` does after the save (the per-meeting override cannot exist yet):
 * the pinned default, else the language detected from the transcript, else null so the model
 * follows the transcript. Passed to `api_save_transcript` as `summaryLanguage` so the Rust core
 * has it for a cloud run. Pure: the detector is injected, and a failing detector means null.
 */
export async function resolveTakeSummaryLanguage(input: {
  pinned: string | null;
  transcriptTexts: string[];
  detect: (texts: string[]) => Promise<string | null>;
}): Promise<string | null> {
  const pinned = input.pinned?.trim();
  if (pinned) return pinned;
  if (input.transcriptTexts.length === 0) return null;
  try {
    const detected = (await input.detect(input.transcriptTexts))?.trim();
    return detected || null;
  } catch {
    return null;
  }
}
