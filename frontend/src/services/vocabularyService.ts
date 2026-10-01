import { invoke } from '@tauri-apps/api/core';

/** One word or name in the vocabulary (`list_dictionary_terms`; the fields keep the database's names). */
export interface DictionaryEntry {
  id: string;
  term: string;
  source: string;
  frequency: number;
  first_seen: string;
  last_seen: string;
  /** What the engine wrote instead, when a correction taught it this word. */
  misheard: string | null;
}

/** The whole preferences object round-trips through `set_app_preferences`; only this field is ours. */
type AppPreferences = { auto_add_to_dictionary: boolean } & Record<string, unknown>;

/** The shared vocabulary (frontend/src-tauri/src/dictionary/commands.rs, api/session_commands.rs). */
export const vocabularyService = {
  list: () => invoke<DictionaryEntry[]>('list_dictionary_terms'),
  /** Adds a word. A word that is already there comes back as the existing entry. */
  add: (term: string) => invoke<DictionaryEntry>('api_create_dictionary_term', { term }),
  rename: (id: string, newTerm: string) => invoke<void>('update_dictionary_term', { id, newTerm }),
  remove: (id: string) => invoke<void>('delete_dictionary_term', { id }),
  /** "Automatically learn corrected words": whether a correction adds its word without being asked. */
  getAutoAdd: async () => (await invoke<AppPreferences>('get_app_preferences')).auto_add_to_dictionary,
  setAutoAdd: async (value: boolean) => {
    const preferences = await invoke<AppPreferences>('get_app_preferences');
    await invoke('set_app_preferences', { preferences: { ...preferences, auto_add_to_dictionary: value } });
  },
};
