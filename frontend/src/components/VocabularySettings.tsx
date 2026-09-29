'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Check, Pencil, Trash2, X } from 'lucide-react';
import { Input } from '@/components/ui/input';
import { Switch } from '@/components/ui/switch';
import { SettingsGroup, SettingsRow } from '@/components/settings/SettingsGroup';
import { confirmAction } from '@/lib/confirmAction';

interface AppPreferences {
  launch_at_startup: boolean;
  always_show_hud: boolean;
  show_in_dock: boolean;
  auto_add_to_dictionary: boolean;
}

interface DictionaryEntry {
  id: string;
  term: string;
  source: string;
  frequency: number;
  first_seen: string;
  last_seen: string;
  misheard: string | null;
}

function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

export function VocabularySettings() {
  const [appPrefs, setAppPrefs] = useState<AppPreferences | null>(null);
  const [entries, setEntries] = useState<DictionaryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editValue, setEditValue] = useState('');
  const [savingId, setSavingId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);

  useEffect(() => {
    invoke<AppPreferences>('get_app_preferences')
      .then(setAppPrefs)
      .catch((error) => console.error('Failed to load app preferences:', error));
  }, []);

  const load = useCallback(async () => {
    try {
      const result = await invoke<DictionaryEntry[]>('list_dictionary_terms');
      setEntries(result);
    } catch (error) {
      console.error('Failed to load dictionary terms:', error);
      toast.error('Failed to load learned words', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const updateAppPreference = useCallback(
    async (patch: Partial<AppPreferences>) => {
      if (!appPrefs) return;
      const previous = appPrefs;
      const next = { ...appPrefs, ...patch };
      setAppPrefs(next);
      try {
        await invoke('set_app_preferences', { preferences: next });
      } catch (error) {
        console.error('Failed to update app preferences:', error);
        setAppPrefs(previous);
      }
    },
    [appPrefs]
  );

  const startEditing = (entry: DictionaryEntry) => {
    setEditingId(entry.id);
    setEditValue(entry.term);
  };

  const cancelEditing = () => {
    setEditingId(null);
    setEditValue('');
  };

  const saveEdit = async (id: string) => {
    const newTerm = editValue.trim();
    if (!newTerm) {
      toast.error('Term cannot be empty');
      return;
    }
    setSavingId(id);
    try {
      await invoke('update_dictionary_term', { id, newTerm });
      setEntries((prev) => prev.map((e) => (e.id === id ? { ...e, term: newTerm } : e)));
      setEditingId(null);
      setEditValue('');
      toast.success('Term updated');
    } catch (error) {
      toast.error('Failed to update term', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSavingId(null);
    }
  };

  const deleteEntry = async (entry: DictionaryEntry) => {
    if (!(await confirmAction(`Delete "${entry.term}" from the learned dictionary?`, { okLabel: 'Delete' }))) {
      return;
    }
    setDeletingId(entry.id);
    try {
      await invoke('delete_dictionary_term', { id: entry.id });
      setEntries((prev) => prev.filter((e) => e.id !== entry.id));
      toast.success('Term deleted');
    } catch (error) {
      toast.error('Failed to delete term', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setDeletingId(null);
    }
  };

  return (
    <div className="space-y-8">
      <div>
        <h3 className="text-lg font-semibold mb-2">Vocabulary</h3>
        <p className="text-sm text-muted-foreground">
          Skjald learns vocabulary automatically whenever you correct a dictated or transcribed
          word - names, products, and anything else the models would otherwise guess at. Each
          correction is remembered here and fed back into future transcriptions.
        </p>
      </div>

      <SettingsGroup title="Preferences">
        <SettingsRow
          title="Automatically learn corrected words"
          description="When you correct a dictated word, remember it to improve future transcriptions"
          control={
            <Switch
              checked={appPrefs?.auto_add_to_dictionary ?? true}
              onCheckedChange={(checked) => updateAppPreference({ auto_add_to_dictionary: checked })}
              disabled={!appPrefs}
            />
          }
        />
      </SettingsGroup>

      <div>
        <div className="mono-label mb-3 text-muted-foreground">
          Learned words{entries.length > 0 ? ` · ${entries.length}` : ''}
        </div>

        {loading ? (
          <div className="animate-pulse space-y-3">
            <div className="h-12 bg-muted rounded"></div>
            <div className="h-12 bg-muted rounded"></div>
            <div className="h-12 bg-muted rounded"></div>
          </div>
        ) : entries.length === 0 ? (
          <div className="text-center py-16 text-muted-foreground border border-dashed border-border rounded-lg">
            No learned words yet. Dictate something, correct it, and Skjald will remember the fix.
          </div>
        ) : (
          <div className="border border-border rounded-lg overflow-hidden">
            <div className="overflow-x-auto">
              <table className="w-full text-sm">
                <thead className="bg-muted text-left text-muted-foreground">
                  <tr>
                    <th className="px-4 py-3 font-medium">Term</th>
                    <th className="px-4 py-3 font-medium">Misheard as</th>
                    <th className="px-4 py-3 font-medium">Frequency</th>
                    <th className="px-4 py-3 font-medium">Last seen</th>
                    <th className="px-4 py-3 font-medium">Source</th>
                    <th className="px-4 py-3 font-medium w-16"></th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-border bg-card">
                  {entries.map((entry) => (
                    <tr key={entry.id} className="hover:bg-muted">
                      <td className="px-4 py-3 font-medium text-foreground">
                        {editingId === entry.id ? (
                          <div className="flex items-center gap-2">
                            <Input
                              autoFocus
                              value={editValue}
                              onChange={(e) => setEditValue(e.target.value)}
                              onKeyDown={(e) => {
                                if (e.key === 'Enter') saveEdit(entry.id);
                                if (e.key === 'Escape') cancelEditing();
                              }}
                              className="h-8"
                              disabled={savingId === entry.id}
                            />
                            <button
                              onClick={() => saveEdit(entry.id)}
                              disabled={savingId === entry.id}
                              className="text-green-600 hover:text-green-700 disabled:opacity-50"
                              title="Save"
                            >
                              <Check className="w-4 h-4" />
                            </button>
                            <button
                              onClick={cancelEditing}
                              disabled={savingId === entry.id}
                              className="text-muted-foreground hover:text-foreground disabled:opacity-50"
                              title="Cancel"
                            >
                              <X className="w-4 h-4" />
                            </button>
                          </div>
                        ) : (
                          <button
                            onClick={() => startEditing(entry)}
                            className="inline-flex items-center gap-1.5 hover:text-blue-600 transition-colors group"
                            title="Click to rename"
                          >
                            {entry.term}
                            <Pencil className="w-3.5 h-3.5 opacity-0 group-hover:opacity-100 transition-opacity" />
                          </button>
                        )}
                      </td>
                      <td className="px-4 py-3 text-muted-foreground">
                        {entry.misheard ? (
                          <span className="italic">{entry.misheard}</span>
                        ) : (
                          <span className="text-muted-foreground">—</span>
                        )}
                      </td>
                      <td className="px-4 py-3 text-muted-foreground">{entry.frequency}</td>
                      <td className="px-4 py-3 text-muted-foreground whitespace-nowrap">
                        {formatDate(entry.last_seen)}
                      </td>
                      <td className="px-4 py-3 text-muted-foreground">{entry.source}</td>
                      <td className="px-4 py-3 text-right">
                        <button
                          onClick={() => deleteEntry(entry)}
                          disabled={deletingId === entry.id}
                          className="text-muted-foreground hover:text-red-600 disabled:opacity-50 transition-colors"
                          title="Delete"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
