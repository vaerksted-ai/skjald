'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { vocabularyService, type DictionaryEntry } from '@/services/vocabularyService';
import { InputRow, RowButton, SettingsCard, SettingsRow, SwitchRow } from '../rows';
import { SettingsDialog } from '../rows/SettingsDialog';
import { findTerm, normalizeTerm, sortTerms, termDescription, withTerm, wordsKeptTitle } from '../vocabulary';

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Settings > Transcription > Vocabulary (sub-page `vocabulary`), the prototype's `vocab` pane:
 * "Teach it a word" with one input row, then "<n> words kept", one row per word with Remove.
 * Rename is a second action on the row, and the switch that decides whether a correction adds
 * its word on its own keeps the last card, as the old page had it.
 */
export function VocabularyPage() {
  const [terms, setTerms] = useState<DictionaryEntry[] | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [draft, setDraft] = useState('');
  const [adding, setAdding] = useState(false);
  const [renaming, setRenaming] = useState<DictionaryEntry | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [autoAdd, setAutoAdd] = useState<boolean | null>(null);

  useEffect(() => {
    let cancelled = false;
    vocabularyService
      .list()
      .then((list) => !cancelled && setTerms(sortTerms(list)))
      .catch((err) => {
        if (cancelled) return;
        console.error('Failed to load the vocabulary:', err);
        setLoadFailed(true);
      });
    vocabularyService
      .getAutoAdd()
      .then((value) => !cancelled && setAutoAdd(value))
      .catch((err) => console.error('Failed to load the learning preference:', err));
    return () => {
      cancelled = true;
    };
  }, []);

  const add = useCallback(async () => {
    const term = normalizeTerm(draft);
    if (!term || adding) return;
    setAdding(true);
    try {
      const entry = await vocabularyService.add(term);
      setTerms((current) => withTerm(current ?? [], entry));
      setDraft('');
    } catch (err) {
      toast.error('The word could not be added', { description: describe(err) });
    } finally {
      setAdding(false);
    }
  }, [draft, adding]);

  const remove = async (entry: DictionaryEntry) => {
    try {
      await vocabularyService.remove(entry.id);
      setTerms((current) => (current ?? []).filter((t) => t.id !== entry.id));
    } catch (err) {
      toast.error('The word could not be removed', { description: describe(err) });
    }
  };

  const startRename = (entry: DictionaryEntry) => {
    setRenaming(entry);
    setRenameDraft(entry.term);
  };

  const renameTerm = normalizeTerm(renameDraft);
  const renameTaken = renaming !== null && findTerm(terms ?? [], renameTerm, renaming.id) !== undefined;
  const renameUnchanged = renaming !== null && renameTerm === renaming.term;
  const canRename = renameTerm !== '' && !renameTaken && !renameUnchanged;

  const saveRename = async () => {
    if (!renaming || !canRename) return;
    const entry = renaming;
    setRenaming(null);
    try {
      await vocabularyService.rename(entry.id, renameTerm);
      setTerms((current) => withTerm(current ?? [], { ...entry, term: renameTerm }));
    } catch (err) {
      toast.error('The word could not be renamed', { description: describe(err) });
    }
  };

  const changeAutoAdd = async (value: boolean) => {
    const previous = autoAdd;
    setAutoAdd(value);
    try {
      await vocabularyService.setAutoAdd(value);
    } catch (err) {
      console.error('Failed to save the learning preference:', err);
      setAutoAdd(previous);
    }
  };

  return (
    <>
      <SettingsCard
        title="Teach it a word"
        description="Names, products and words the models would otherwise guess at. Used by transcription, outcomes and dictation, on every session."
      >
        <InputRow
          title="New word"
          description="Danish compounds and German case endings included."
          value={draft}
          onChange={setDraft}
          placeholder="e.g. Bergman & Co"
          onEnter={add}
          action={{ label: 'Add', onClick: add, disabled: normalizeTerm(draft) === '' || adding }}
        />
      </SettingsCard>

      {terms !== null && (
        <SettingsCard title={wordsKeptTitle(terms.length)}>
          {terms.length === 0 ? (
            <SettingsRow description="Words you add here, or choose when you correct a line, are kept here." />
          ) : (
            terms.map((entry) => (
              <SettingsRow
                key={entry.id}
                title={entry.term}
                description={termDescription(entry)}
                control={
                  <div className="flex shrink-0 gap-2">
                    <RowButton onClick={() => startRename(entry)}>Rename</RowButton>
                    <RowButton onClick={() => remove(entry)}>Remove</RowButton>
                  </div>
                }
              />
            ))
          )}
        </SettingsCard>
      )}
      {loadFailed && terms === null && (
        <SettingsCard title="Words kept">
          <SettingsRow description="The vocabulary could not be read. Leave Settings and open it again." />
        </SettingsCard>
      )}

      <SettingsCard>
        <SwitchRow
          title="Automatically learn corrected words"
          description="When you correct a dictated word, remember it to improve future transcriptions"
          checked={autoAdd ?? true}
          onCheckedChange={changeAutoAdd}
          disabled={autoAdd === null}
        />
      </SettingsCard>

      <SettingsDialog
        open={renaming !== null}
        onOpenChange={(open) => !open && setRenaming(null)}
        title="Rename word"
        description={renameTaken ? 'That word is already in the list.' : undefined}
      >
        <input
          type="text"
          value={renameDraft}
          onChange={(e) => setRenameDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') saveRename();
          }}
          aria-label="Word"
          className="mb-4 h-11 w-full rounded-[13px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3.5 text-[16px] text-ink placeholder:text-ink-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
        <div className="flex justify-end gap-2.5">
          <RowButton onClick={() => setRenaming(null)}>Cancel</RowButton>
          <RowButton onClick={saveRename} disabled={!canRename}>
            Save
          </RowButton>
        </div>
      </SettingsDialog>
    </>
  );
}
