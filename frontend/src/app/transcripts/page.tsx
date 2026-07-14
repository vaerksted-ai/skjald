'use client';

import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { ArrowLeft, ChevronDown, ChevronRight, FileText, Mic, Trash2 } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { ConfirmationModal } from '@/components/ConfirmationModel/confirmation-modal';

interface MeetingSummary {
  id: string;
  title: string;
  createdAt: string;
}

interface DictationEntry {
  id: string;
  text: string;
  created_at: string;
  duration_ms: number | null;
}

type TranscriptItem =
  | { kind: 'meeting'; id: string; title: string; timestamp: string }
  | { kind: 'dictation'; id: string; text: string; timestamp: string; durationMs: number | null };

type FilterKey = 'all' | 'meetings' | 'dictations';

const FILTERS: { key: FilterKey; label: string }[] = [
  { key: 'all', label: 'All' },
  { key: 'meetings', label: 'Meetings' },
  { key: 'dictations', label: 'Dictations' },
];

function formatTimestamp(iso: string): string {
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

function formatDuration(ms: number | null): string | null {
  if (!ms || ms <= 0) return null;
  const totalSeconds = Math.round(ms / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return minutes > 0 ? `${minutes}m ${seconds}s` : `${seconds}s`;
}

export default function TranscriptsPage() {
  const router = useRouter();
  const [items, setItems] = useState<TranscriptItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [filter, setFilter] = useState<FilterKey>('all');
  const [expandedIds, setExpandedIds] = useState<Set<string>>(new Set());
  const [deleteTarget, setDeleteTarget] = useState<string | null>(null);

  const loadItems = useCallback(async () => {
    setIsLoading(true);
    try {
      const [meetingsRaw, dictationsRaw] = await Promise.all([
        invoke('api_get_meetings'),
        invoke('list_dictations'),
      ]);

      const meetings = meetingsRaw as MeetingSummary[];
      const dictations = dictationsRaw as DictationEntry[];

      const meetingItems: TranscriptItem[] = meetings.map((m) => ({
        kind: 'meeting',
        id: m.id,
        title: m.title,
        timestamp: m.createdAt,
      }));

      const dictationItems: TranscriptItem[] = dictations.map((d) => ({
        kind: 'dictation',
        id: d.id,
        text: d.text,
        timestamp: d.created_at,
        durationMs: d.duration_ms,
      }));

      const merged = [...meetingItems, ...dictationItems].sort(
        (a, b) => new Date(b.timestamp).getTime() - new Date(a.timestamp).getTime()
      );

      setItems(merged);
    } catch (error) {
      console.error('Failed to load transcripts:', error);
      toast.error('Failed to load transcripts', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    loadItems();
  }, [loadItems]);

  const filteredItems = useMemo(() => {
    if (filter === 'meetings') return items.filter((item) => item.kind === 'meeting');
    if (filter === 'dictations') return items.filter((item) => item.kind === 'dictation');
    return items;
  }, [items, filter]);

  const toggleExpanded = (id: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const handleDeleteConfirm = async () => {
    if (!deleteTarget) return;
    const id = deleteTarget;
    setDeleteTarget(null);
    try {
      await invoke('delete_dictation', { id });
      setItems((prev) => prev.filter((item) => !(item.kind === 'dictation' && item.id === id)));
      toast.success('Dictation deleted');
    } catch (error) {
      console.error('Failed to delete dictation:', error);
      toast.error('Failed to delete dictation', {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  };

  return (
    <div className="h-screen bg-gray-50 flex flex-col">
      {/* Fixed Header */}
      <div className="sticky top-0 z-10 bg-gray-50 border-b border-gray-200">
        <div className="max-w-4xl mx-auto px-8 py-6">
          <div className="flex items-center gap-4">
            <button
              onClick={() => router.back()}
              className="flex items-center gap-2 text-gray-600 hover:text-gray-900 transition-colors"
            >
              <ArrowLeft className="w-5 h-5" />
              <span>Back</span>
            </button>
            <h1 className="text-3xl font-bold">Transcripts</h1>
          </div>
        </div>
      </div>

      {/* Scrollable Content */}
      <div className="flex-1 overflow-y-auto">
        <div className="max-w-4xl mx-auto p-8 pt-6">
          {/* Filter pills */}
          <div className="flex items-center gap-2 mb-6">
            {FILTERS.map((f) => (
              <button
                key={f.key}
                onClick={() => setFilter(f.key)}
                className={`px-4 py-1.5 text-sm font-medium rounded-full transition-colors ${
                  filter === f.key
                    ? 'bg-blue-600 text-white'
                    : 'bg-white text-gray-600 border border-gray-200 hover:bg-gray-100'
                }`}
              >
                {f.label}
              </button>
            ))}
          </div>

          {isLoading ? (
            <div className="text-center text-gray-500 py-12">Loading...</div>
          ) : filteredItems.length === 0 ? (
            <div className="text-center text-gray-500 py-12">
              No {filter === 'all' ? 'transcripts' : filter} yet.
            </div>
          ) : (
            <div className="space-y-2">
              {filteredItems.map((item) => {
                if (item.kind === 'meeting') {
                  return (
                    <div
                      key={`meeting-${item.id}`}
                      onClick={() => router.push(`/meeting-details?id=${item.id}`)}
                      className="flex items-center gap-3 bg-white border border-gray-200 rounded-lg px-4 py-3 cursor-pointer hover:bg-gray-50 transition-colors"
                    >
                      <div className="flex-shrink-0 flex items-center justify-center w-8 h-8 rounded-full bg-blue-100">
                        <FileText className="w-4 h-4 text-blue-600" />
                      </div>
                      <div className="flex-1 min-w-0">
                        <p className="font-medium text-gray-900 truncate">{item.title}</p>
                        <p className="text-xs text-gray-500">{formatTimestamp(item.timestamp)}</p>
                      </div>
                    </div>
                  );
                }

                const isExpanded = expandedIds.has(item.id);
                const duration = formatDuration(item.durationMs);

                return (
                  <div
                    key={`dictation-${item.id}`}
                    onClick={() => toggleExpanded(item.id)}
                    className="bg-white border border-gray-200 rounded-lg px-4 py-3 cursor-pointer hover:bg-gray-50 transition-colors"
                  >
                    <div className="flex items-center gap-3">
                      <div className="flex-shrink-0 flex items-center justify-center w-8 h-8 rounded-full bg-purple-100">
                        <Mic className="w-4 h-4 text-purple-600" />
                      </div>
                      <div className="flex-1 min-w-0">
                        <p className={`text-gray-900 ${isExpanded ? 'whitespace-pre-wrap break-words' : 'truncate'}`}>
                          {item.text}
                        </p>
                        <p className="text-xs text-gray-500">
                          {formatTimestamp(item.timestamp)}
                          {duration ? ` · ${duration}` : ''}
                        </p>
                      </div>
                      <button
                        onClick={(e) => {
                          e.stopPropagation();
                          setDeleteTarget(item.id);
                        }}
                        className="flex-shrink-0 hover:text-red-600 p-1.5 rounded-md hover:bg-red-50 transition-colors"
                        aria-label="Delete dictation"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                      {isExpanded ? (
                        <ChevronDown className="w-4 h-4 text-gray-400 flex-shrink-0" />
                      ) : (
                        <ChevronRight className="w-4 h-4 text-gray-400 flex-shrink-0" />
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      <ConfirmationModal
        isOpen={deleteTarget !== null}
        text="Are you sure you want to delete this dictation? This action cannot be undone."
        onConfirm={handleDeleteConfirm}
        onCancel={() => setDeleteTarget(null)}
      />
    </div>
  );
}
