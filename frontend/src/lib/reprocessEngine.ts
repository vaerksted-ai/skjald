/**
 * Which speech engine "Transcribe again" uses for the language the person picks.
 *
 * Choosing the language afterwards is how a recording made with the wrong engine gets fixed: a
 * Danish meeting transcribed by Parakeet comes out as English nonsense, and the person should not
 * have to change the app's engine setting to repair one meeting. Danish goes to hviske when its
 * files are on this device; everything else stays with the engine the person has set up.
 */

export type SpeechProvider = 'localWhisper' | 'parakeet' | 'hviske' | string;

export interface ReprocessEngine {
  /** What `start_retranscription_command` gets as `provider`. */
  provider: SpeechProvider | null;
  /** What it gets as `language`: only Whisper can be told, the others listen for themselves. */
  language: string | null;
  /** The engine's name for the sheet ("hviske", "Whisper", "Parakeet"). */
  label: string;
  /** Set when the better engine for this language is not there; the sheet says so. */
  note: string | null;
}

const LABELS: Record<string, string> = {
  localWhisper: 'Whisper',
  parakeet: 'Parakeet',
  hviske: 'hviske (Danish)',
};

export function engineLabel(provider: SpeechProvider | null | undefined): string {
  if (!provider) return 'the current engine';
  return LABELS[provider] ?? provider;
}

/**
 * @param chosen        a language code from the sheet, or 'auto'
 * @param configured    the engine in Settings (what a new recording uses)
 * @param hviskeInstalled whether hviske's files are on this device
 */
export function engineForLanguage(chosen: string, configured: SpeechProvider | null | undefined, hviskeInstalled: boolean): ReprocessEngine {
  const auto = !chosen || chosen === 'auto' || chosen === 'auto-translate';

  if (chosen === 'da') {
    if (configured === 'hviske' || hviskeInstalled) {
      // hviske is Danish only: the language argument changes nothing for it.
      return { provider: 'hviske', language: null, label: engineLabel('hviske'), note: null };
    }
    return {
      provider: configured ?? null,
      language: configured === 'localWhisper' ? 'da' : null,
      label: engineLabel(configured),
      note: 'hviske, the Danish model, is not installed on this Mac. Add it under Settings, Models, to transcribe Danish much more accurately.',
    };
  }

  const provider = configured ?? null;
  // Parakeet and hviske pick the language themselves; only Whisper can be told.
  const language = auto || provider !== 'localWhisper' ? null : chosen;
  // hviske hears Danish only: a language other than Danish needs a different engine than the configured one.
  if (provider === 'hviske' && !auto) {
    return {
      provider: 'localWhisper',
      language: chosen,
      label: engineLabel('localWhisper'),
      note: 'hviske only hears Danish, so this language is transcribed with Whisper.',
    };
  }
  return { provider, language, label: engineLabel(provider), note: null };
}
