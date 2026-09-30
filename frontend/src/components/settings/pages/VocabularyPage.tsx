'use client';

import { VocabularySettings } from '@/components/VocabularySettings';

/**
 * Settings > Transcription > Vocabulary (sub-page `vocabulary`).
 *
 * Design rows (prototype `vocab`):
 * - "Teach it a word" ("Names, products and words the models would otherwise guess at. Used by
 *   transcription, outcomes and dictation, on every session."): InputRow "New word" ("Danish
 *   compounds and German case endings included.", placeholder "e.g. Bergman & Co", action Add).
 * - "<n> words kept": one ButtonRow per word, title the word, action Remove.
 *
 * For now the existing VocabularySettings, unchanged.
 */
export function VocabularyPage() {
  return <VocabularySettings />;
}
