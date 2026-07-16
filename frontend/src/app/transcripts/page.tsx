'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, FileText, Mic, Search, Trash2, X } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { ConfirmationModal } from '@/components/ConfirmationModel/confirmation-modal';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from '@/components/ui/input-group';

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

const SEARCH_PLACEHOLDERS: Record<FilterKey, string> = {
  all: 'Search meetings and dictations...',
  meetings: 'Search meetings...',
  dictations: 'Search dictations...',
};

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
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const searchInputRef = useRef<HTMLInputElement>(null);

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
    let result = items;
    if (filter === 'meetings') result = result.filter((item) => item.kind === 'meeting');
    if (filter === 'dictations') result = result.filter((item) => item.kind === 'dictation');

    const query = searchQuery.trim().toLowerCase();
    if (query) {
      result = result.filter((item) =>
        (item.kind === 'meeting' ? item.title : item.text).toLowerCase().includes(query)
      );
    }

    return result;
  }, [items, filter, searchQuery]);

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
          <h1 className="text-3xl font-bold">Transcripts</h1>
        </div>
      </div>

      {/* Scrollable Content */}
      <div className="flex-1 overflow-y-auto">
        <div className="max-w-4xl mx-auto p-8 pt-6">
          {/* Filter pills + search */}
          <div className="flex items-center justify-between mb-6">
            <div className="flex items-center gap-2">
              {FILTERS.map((f) => (
                <button
                  key={f.key}
                  onClick={() => setFilter(f.key)}
                  className={`px-4 py-1.5 text-sm font-medium rounded-full transition-colors ${
                    filter === f.key
                      ? 'bg-white shadow-sm text-gray-900'
                      : 'text-gray-600 hover:bg-white hover:shadow-sm'
                  }`}
                >
                  {f.label}
                </button>
              ))}
            </div>

            <div
              className="flex items-center"
              onMouseEnter={() => setSearchOpen(true)}
              onMouseLeave={() => {
                if (!searchQuery) setSearchOpen(false);
              }}
            >
              <div
                className={`overflow-hidden transition-all duration-200 ${
                  searchOpen ? 'w-56 mr-1' : 'w-0 mr-0'
                }`}
              >
                <InputGroup className="h-7 w-56 border-0 shadow-none has-[[data-slot=input-group-control]:focus-visible]:ring-0">
                  <InputGroupInput
                    ref={searchInputRef}
                    placeholder={SEARCH_PLACEHOLDERS[filter]}
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    onBlur={() => {
                      if (!searchQuery) setSearchOpen(false);
                    }}
                    className="text-xs placeholder:text-xs"
                  />
                  {searchQuery && (
                    <InputGroupAddon align="inline-end" className="py-1 pr-2">
                      <InputGroupButton size="icon-xs" onClick={() => setSearchQuery('')}>
                        <X className="w-3.5 h-3.5" />
                      </InputGroupButton>
                    </InputGroupAddon>
                  )}
                </InputGroup>
              </div>
              <button
                onClick={() => {
                  setSearchOpen(true);
                  requestAnimationFrame(() => searchInputRef.current?.focus());
                }}
                aria-label="Search"
                className="flex-shrink-0 p-1.5 rounded-md hover:bg-gray-200 text-gray-500 transition-colors"
              >
                <Search className="w-4 h-4" />
              </button>
            </div>
          </div>

          {isLoading ? (
            <div className="text-center text-gray-500 py-12">Loading...</div>
          ) : filteredItems.length === 0 ? (
            <div className="text-center text-gray-500 py-12">
              {searchQuery.trim()
                ? 'No results match your search.'
                : `No ${filter === 'all' ? 'transcripts' : filter} yet.`}
            </div>
          ) : (
            <div className="space-y-2">
              {filteredItems.map((item) => {
                if (item.kind === 'meeting') {
                  return (
                    <div
                      key={`meeting-${item.id}`}
                      onClick={() => router.push(`/meeting-details?id=${item.id}`)}
                      className="flex items-center gap-3 rounded-lg px-4 py-1 cursor-pointer hover:bg-white hover:shadow-sm transition-colors"
                    >
                      <FileText className="w-4 h-4 text-gray-500 flex-shrink-0" />
                      <div className="flex-1 min-w-0">
                        <p className="text-sm font-medium text-gray-900 truncate">{item.title}</p>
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
                    className="rounded-lg px-4 py-1 cursor-pointer hover:bg-white hover:shadow-sm transition-colors"
                  >
                    <div className="flex items-center gap-3">
                      <Mic className="w-4 h-4 text-gray-500 flex-shrink-0" />
                      <div className="flex-1 min-w-0">
                        <p className={`text-sm text-gray-900 ${isExpanded ? 'whitespace-pre-wrap break-words' : 'truncate'}`}>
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
