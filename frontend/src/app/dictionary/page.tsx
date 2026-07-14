'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { ArrowLeft, BookOpen, Check, Pencil, Trash2, X } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Input } from '@/components/ui/input';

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
  });
}

export default function DictionaryPage() {
  const router = useRouter();
  const [entries, setEntries] = useState<DictionaryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editValue, setEditValue] = useState('');
  const [savingId, setSavingId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);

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
    if (!window.confirm(`Delete "${entry.term}" from the learned dictionary?`)) {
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
    <div className="h-screen bg-gray-50 flex flex-col">
      {/* Fixed Header */}
      <div className="sticky top-0 z-10 bg-gray-50 border-b border-gray-200">
        <div className="max-w-5xl mx-auto px-8 py-6">
          <div className="flex items-center gap-4">
            <button
              onClick={() => router.back()}
              className="flex items-center gap-2 text-gray-600 hover:text-gray-900 transition-colors"
            >
              <ArrowLeft className="w-5 h-5" />
              <span>Back</span>
            </button>
            <h1 className="text-3xl font-bold flex items-center gap-2">
              <BookOpen className="w-7 h-7" />
              Learned Words
            </h1>
          </div>
        </div>
      </div>

      {/* Scrollable Content */}
      <div className="flex-1 overflow-y-auto">
        <div className="max-w-5xl mx-auto p-8 pt-6">
          <p className="text-sm text-gray-600 mb-6">
            Skjald learns vocabulary automatically whenever you correct a dictated or
            transcribed word - each correction is remembered here and fed back into future
            transcriptions. Rename or remove any entries that were learned incorrectly.
          </p>

          {loading ? (
            <div className="animate-pulse space-y-3">
              <div className="h-12 bg-gray-200 rounded"></div>
              <div className="h-12 bg-gray-200 rounded"></div>
              <div className="h-12 bg-gray-200 rounded"></div>
            </div>
          ) : entries.length === 0 ? (
            <div className="text-center py-16 text-gray-500 border border-dashed border-gray-300 rounded-lg">
              No learned words yet. Dictate something, correct it, and Skjald will remember the
              fix.
            </div>
          ) : (
            <div className="border border-gray-200 rounded-lg overflow-hidden">
              <div className="overflow-x-auto">
                <table className="w-full text-sm">
                  <thead className="bg-gray-100 text-left text-gray-600">
                    <tr>
                      <th className="px-4 py-3 font-medium">Term</th>
                      <th className="px-4 py-3 font-medium">Misheard as</th>
                      <th className="px-4 py-3 font-medium">Frequency</th>
                      <th className="px-4 py-3 font-medium">Last seen</th>
                      <th className="px-4 py-3 font-medium">Source</th>
                      <th className="px-4 py-3 font-medium w-16"></th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-gray-200 bg-white">
                    {entries.map((entry) => (
                      <tr key={entry.id} className="hover:bg-gray-50">
                        <td className="px-4 py-3 font-medium text-gray-900">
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
                                className="text-gray-400 hover:text-gray-600 disabled:opacity-50"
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
                        <td className="px-4 py-3 text-gray-500">
                          {entry.misheard ? (
                            <span className="italic">{entry.misheard}</span>
                          ) : (
                            <span className="text-gray-300">—</span>
                          )}
                        </td>
                        <td className="px-4 py-3 text-gray-700">{entry.frequency}</td>
                        <td className="px-4 py-3 text-gray-500 whitespace-nowrap">
                          {formatDate(entry.last_seen)}
                        </td>
                        <td className="px-4 py-3 text-gray-500">{entry.source}</td>
                        <td className="px-4 py-3 text-right">
                          <button
                            onClick={() => deleteEntry(entry)}
                            disabled={deletingId === entry.id}
                            className="text-gray-400 hover:text-red-600 disabled:opacity-50 transition-colors"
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
    </div>
  );
}
