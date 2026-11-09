'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { IosSpeakersScreen } from '@/components/ios/settings/IosSpeakersScreen';
import { useConfig } from '@/contexts/ConfigContext';
import { useRecentLanguages } from '@/hooks/useRecentLanguages';
import { MEETING_LANGUAGES } from '@/lib/meetingLanguage';
import { LANGUAGE_OPTIONS } from '@/lib/summary-languages';
import { vocabularyService, type DictionaryEntry } from '@/services/vocabularyService';
import { OptionDialog } from '../OptionDialog';
import { RadioListRows, RowButton, SettingsCard, SettingsIntro, SettingsNote, SwitchRow } from '../rows';
import { SettingsDialog } from '../rows/SettingsDialog';
import { outcomeChipCode, outcomeChips, outcomeLanguageOptions } from '../languages';
import { findTerm, normalizeTerm, sortTerms, withTerm } from '../vocabulary';

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** What the word dialog is doing: adding a new word, or changing one that is kept. */
type WordDialog = { kind: 'add' } | { kind: 'edit'; entry: DictionaryEntry } | null;

const CHIP =
  'press glass relative px-3.5 py-2 text-[0.875rem] font-semibold text-fg before:absolute before:inset-x-0 before:-inset-y-[6px] before:content-[""] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * Settings > Language (prototype `lang`): the meeting language, the language the notes are
 * written in, and the words it should know. (There is no app language: the UI is English.)
 *
 * "Meeting language" is the transcription language every recording starts with (`primaryLanguage`,
 * synced to the core by `setSelectedLanguage`); the recording screen's menu still overrides it
 * for one meeting. Auto decides per chunk, which on a small on-device model turns a short
 * Danish line into Icelandic or Japanese, so a person who mostly speaks one language should
 * pin it. (The dictation default reset below is a separate preference.)
 */
export function LanguagePage() {
  const { pinned, setPinned } = useRecentLanguages();
  const { selectedLanguage, setSelectedLanguage } = useConfig();
  const [pickingOther, setPickingOther] = useState(false);
  const [terms, setTerms] = useState<DictionaryEntry[] | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [autoAdd, setAutoAdd] = useState<boolean | null>(null);
  const [dialog, setDialog] = useState<WordDialog>(null);
  const [draft, setDraft] = useState('');

  useEffect(() => {
    // Transcription is automatic: drop a language an older build pinned it to.
    invoke<{ default_language: string }>('get_transcript_language_preferences')
      .then((prefs) => {
        if (prefs.default_language !== 'auto') return invoke('set_transcript_default_language', { language: 'auto' });
      })
      .catch((error) => console.error('Failed to reset the transcription language:', error));
    let cancelled = false;
    vocabularyService
      .list()
      .then((list) => !cancelled && setTerms(sortTerms(list)))
      .catch((error) => {
        if (cancelled) return;
        console.error('Failed to load the vocabulary:', error);
        setLoadFailed(true);
      });
    vocabularyService
      .getAutoAdd()
      .then((value) => !cancelled && setAutoAdd(value))
      .catch((error) => console.error('Failed to load the learning preference:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  const chips = outcomeChips(pinned);
  const options = outcomeLanguageOptions(chips.options);

  const openAdd = () => {
    setDraft('');
    setDialog({ kind: 'add' });
  };
  const openEdit = (entry: DictionaryEntry) => {
    setDraft(entry.term);
    setDialog({ kind: 'edit', entry });
  };

  const term = normalizeTerm(draft);
  const editing = dialog?.kind === 'edit' ? dialog.entry : null;
  const taken = term !== '' && findTerm(terms ?? [], term, editing?.id) !== undefined;
  const unchanged = editing !== null && term === editing.term;
  const canSave = term !== '' && !taken && !unchanged;

  const save = useCallback(async () => {
    if (!dialog || !canSave) return;
    setDialog(null);
    try {
      if (dialog.kind === 'add') {
        const entry = await vocabularyService.add(term);
        setTerms((current) => withTerm(current ?? [], entry));
      } else {
        await vocabularyService.rename(dialog.entry.id, term);
        setTerms((current) => withTerm(current ?? [], { ...dialog.entry, term }));
      }
    } catch (error) {
      toast.error('The word could not be saved', { description: describe(error) });
    }
  }, [dialog, canSave, term]);

  const remove = async (entry: DictionaryEntry) => {
    setDialog(null);
    try {
      await vocabularyService.remove(entry.id);
      setTerms((current) => (current ?? []).filter((t) => t.id !== entry.id));
    } catch (error) {
      toast.error('The word could not be removed', { description: describe(error) });
    }
  };

  const changeAutoAdd = async (value: boolean) => {
    const previous = autoAdd;
    setAutoAdd(value);
    try {
      await vocabularyService.setAutoAdd(value);
    } catch (error) {
      console.error('Failed to save the learning preference:', error);
      setAutoAdd(previous);
    }
  };

  return (
    <>
      <SettingsIntro>Set the language your meetings are usually held in, and the language the notes are written in.</SettingsIntro>

      <SettingsCard title="Meeting language">
        <RadioListRows
          label="Meeting language"
          options={MEETING_LANGUAGES.map((option) => ({
            value: option.id,
            label: option.label,
            description: option.sub([]),
          }))}
          value={MEETING_LANGUAGES.some((option) => option.id === selectedLanguage) ? selectedLanguage : undefined}
          onValueChange={setSelectedLanguage}
        />
        <SettingsNote className="mt-3">
          Every new recording starts in this language. Auto-detect can mistake a short line for another language, so if
          your meetings are mostly in one, pick it. You can change it for a single meeting from the recording screen.
        </SettingsNote>
      </SettingsCard>

      <SettingsCard title="Notes written in" className="mt-2">
        <RadioListRows
          label="Notes written in"
          options={options}
          value={chips.value}
          onValueChange={(value) => {
            const code = outcomeChipCode(value);
            if (code === undefined) setPickingOther(true);
            else setPinned(code);
          }}
        />
      </SettingsCard>

      <SettingsCard title="Words it should know" className="mt-2">
        {terms !== null && (
          <div className="flex flex-wrap gap-2 pt-2">
            {terms.map((entry) => (
              <button key={entry.id} type="button" onClick={() => openEdit(entry)} className={CHIP}>
                {entry.term}
              </button>
            ))}
            <button
              type="button"
              onClick={openAdd}
              className="press relative rounded-full border-[0.5px] border-dashed border-glass-edge px-3.5 py-2 text-[0.875rem] font-semibold text-cyan before:absolute before:inset-x-0 before:-inset-y-[6px] before:content-[''] hover:border-cyan/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              Add
            </button>
          </div>
        )}
        {loadFailed && terms === null && (
          <p className="pt-2 text-[0.8125rem] text-ink-muted">The words could not be read. Leave Settings and open it again.</p>
        )}
        <SettingsNote className="mt-4">
          Names and product words you fix in a transcript land here on their own.
        </SettingsNote>
      </SettingsCard>

      <SettingsCard>
        <SwitchRow
          title="Learn the words I correct"
          description="When you correct a dictated word, remember it to improve future transcriptions."
          checked={autoAdd ?? true}
          onCheckedChange={changeAutoAdd}
          disabled={autoAdd === null}
        />
      </SettingsCard>

      <IosSpeakersScreen meetingId={null} hideDone />

      <OptionDialog
        open={pickingOther}
        onOpenChange={setPickingOther}
        title="Notes written in"
        options={LANGUAGE_OPTIONS.map((option) => ({ value: option.code, label: option.label }))}
        selected={pinned ? [pinned] : []}
        onChange={setPinned}
      />

      <SettingsDialog
        open={dialog !== null}
        onOpenChange={(open) => !open && setDialog(null)}
        title={dialog?.kind === 'edit' ? 'Change word' : 'Add a word'}
        description={taken ? 'That word is already in the list.' : undefined}
      >
        <input
          type="text"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') void save();
          }}
          placeholder="e.g. Bergman & Co"
          aria-label="Word"
          autoFocus
          className="mb-4 min-h-11 py-2 w-full rounded-field border-[0.5px] border-glass-edge bg-glass px-3.5 text-[1rem] text-fg placeholder:text-dim focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
        <div className="flex items-center justify-end gap-2.5">
          {editing && <RowButton onClick={() => void remove(editing)}>Remove</RowButton>}
          <RowButton onClick={() => setDialog(null)}>Cancel</RowButton>
          <RowButton onClick={() => void save()} disabled={!canSave}>
            Save
          </RowButton>
        </div>
      </SettingsDialog>
    </>
  );
}
