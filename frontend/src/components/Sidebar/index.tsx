'use client';

import React, { useState, useMemo, useEffect, useCallback } from 'react';
import { ChevronDown, ChevronRight, ChevronLeft, Settings, Calendar, StickyNote, Home, Trash2, Mic, Square, Pause, Play, Plus, Search, Pencil, NotebookPen, SearchIcon, X, Upload, FileText } from 'lucide-react';
import { useRouter, usePathname } from 'next/navigation';
import { useSidebar } from './SidebarProvider';
import type { CurrentMeeting } from '@/components/Sidebar/SidebarProvider';
import { ConfirmationModal } from '../ConfirmationModel/confirmation-modal';
import { ModelConfig } from '@/components/ModelSettingsModal';
import { SettingTabs } from '../SettingTabs';
import { TranscriptModelProps } from '@/components/TranscriptSettings';
import Analytics from '@/lib/analytics';
import { invoke } from '@tauri-apps/api/core';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { toast } from 'sonner';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useConfig } from '@/contexts/ConfigContext';
import { formatDuration } from '@/lib/utils';

import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogTitle,
} from "@/components/ui/dialog"
import { VisuallyHidden } from "@/components/ui/visually-hidden"

import { MessageToast } from '../MessageToast';
import { formatMeetingOneLinerDate } from '../MeetingOneLiner';
import Logo from '../Logo';
import Info from '../Info';
import { ComplianceNotification } from '../ComplianceNotification';
import { Input } from '../ui/input';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from '../ui/input-group';

interface SidebarItem {
  id: string;
  title: string;
  type: 'folder' | 'file';
  children?: SidebarItem[];
}

const Sidebar: React.FC = () => {
  const router = useRouter();
  const pathname = usePathname();
  const {
    currentMeeting,
    setCurrentMeeting,
    sidebarItems,
    isCollapsed,
    toggleCollapse,
    handleRecordingToggle,
    searchTranscripts,
    searchResults,
    isSearching,
    meetings,
    setMeetings,
    serverAddress
  } = useSidebar();

  // Get recording state from RecordingStateContext (single source of truth)
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { isPausing, isResuming, isStopping: isStoppingRecording, pauseRecording, resumeRecording, stopRecording } = useGlobalRecordingControls();
  const { openImportDialog } = useImportDialog();
  const { betaFeatures } = useConfig();
  const [expandedFolders, setExpandedFolders] = useState<Set<string>>(new Set(['meetings']));
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [isSearchOpen, setIsSearchOpen] = useState<boolean>(false);
  const [showModelSettings, setShowModelSettings] = useState(false);
  const [modelConfig, setModelConfig] = useState<ModelConfig>({
    provider: 'ollama',
    model: '',
    whisperModel: '',
    apiKey: null,
    ollamaEndpoint: null
  });
  const [transcriptModelConfig, setTranscriptModelConfig] = useState<TranscriptModelProps>({
    provider: 'parakeet',
    model: 'parakeet-tdt-0.6b-v3-int8',
  });
  const [settingsSaveSuccess, setSettingsSaveSuccess] = useState<boolean | null>(null);

  // State for edit modal
  const [editModalState, setEditModalState] = useState<{ isOpen: boolean; meetingId: string | null; currentTitle: string }>({
    isOpen: false,
    meetingId: null,
    currentTitle: ''
  });
  const [editingTitle, setEditingTitle] = useState<string>('');

  // useEffect(() => {
  //   if (settingsSaveSuccess !== null) {
  //     const timer = setTimeout(() => {
  //       setSettingsSaveSuccess(null);
  //     }, 3000);
  //   }
  // }, [settingsSaveSuccess]);


  const [deleteModalState, setDeleteModalState] = useState<{ isOpen: boolean; itemId: string | null }>({ isOpen: false, itemId: null });

  useEffect(() => {
    // Note: Don't set hardcoded defaults - let DB be the source of truth
    const fetchModelConfig = async () => {
      // Only make API call if serverAddress is loaded
      if (!serverAddress) {
        console.log('Waiting for server address to load before fetching model config');
        return;
      }

      try {
        const data = await invoke('api_get_model_config') as any;
        if (data && data.provider !== null) {
          // Fetch API key if not included and provider requires it
          if (data.provider !== 'ollama' && !data.apiKey) {
            try {
              const apiKeyData = await invoke('api_get_api_key', {
                provider: data.provider
              }) as string;
              data.apiKey = apiKeyData;
            } catch (err) {
              console.error('Failed to fetch API key:', err);
            }
          }
          setModelConfig(data);
        }
      } catch (error) {
        console.error('Failed to fetch model config:', error);
      }
    };

    fetchModelConfig();
  }, [serverAddress]);


  useEffect(() => {
    // Note: Don't set hardcoded defaults - let DB be the source of truth
    const fetchTranscriptSettings = async () => {
      // Only make API call if serverAddress is loaded
      if (!serverAddress) {
        console.log('Waiting for server address to load before fetching transcript settings');
        return;
      }

      try {
        const data = await invoke('api_get_transcript_config') as any;
        if (data && data.provider !== null) {
          setTranscriptModelConfig(data);
        }
      } catch (error) {
        console.error('Failed to fetch transcript settings:', error);
      }
    };
    fetchTranscriptSettings();
  }, [serverAddress]);

  // Listen for model config updates from other components
  useEffect(() => {
    const setupListener = async () => {
      const { listen } = await import('@tauri-apps/api/event');
      const unlisten = await listen<ModelConfig>('model-config-updated', (event) => {
        console.log('Sidebar received model-config-updated event:', event.payload);
        setModelConfig(event.payload);
      });

      return unlisten;
    };

    let cleanup: (() => void) | undefined;
    setupListener().then(fn => cleanup = fn);

    return () => {
      cleanup?.();
    };
  }, []);



  // Handle model config save
  const handleSaveModelConfig = async (config: ModelConfig) => {
    try {
      await invoke('api_save_model_config', {
        provider: config.provider,
        model: config.model,
        whisperModel: config.whisperModel,
        apiKey: config.apiKey,
        ollamaEndpoint: config.ollamaEndpoint,
      });

      setModelConfig(config);
      console.log('Model config saved successfully');
      setSettingsSaveSuccess(true);

      // Emit event to sync other components
      const { emit } = await import('@tauri-apps/api/event');
      await emit('model-config-updated', config);

      // Track settings change
      await Analytics.trackSettingsChanged('model_config', `${config.provider}_${config.model}`);
    } catch (error) {
      console.error('Error saving model config:', error);
      setSettingsSaveSuccess(false);
    }
  };

  const handleSaveTranscriptConfig = async (updatedConfig?: TranscriptModelProps) => {
    try {
      const configToSave = updatedConfig || transcriptModelConfig;
      const payload = {
        provider: configToSave.provider,
        model: configToSave.model,
        apiKey: configToSave.apiKey ?? null
      };
      console.log('Saving transcript config with payload:', payload);

      await invoke('api_save_transcript_config', {
        provider: payload.provider,
        model: payload.model,
        apiKey: payload.apiKey,
      });


      setSettingsSaveSuccess(true);

      // Track settings change
      const transcriptConfigToSave = updatedConfig || transcriptModelConfig;
      await Analytics.trackSettingsChanged('transcript_config', `${transcriptConfigToSave.provider}_${transcriptConfigToSave.model}`);
    } catch (error) {
      console.error('Failed to save transcript config:', error);
      setSettingsSaveSuccess(false);
    }
  };

  // Handle search input changes
  const handleSearchChange = useCallback(async (value: string) => {
    setSearchQuery(value);

    // If search query is empty, just return to normal view
    if (!value.trim()) return;

    // Search through transcripts
    await searchTranscripts(value);

    // Make sure the meetings folder is expanded when searching
    if (!expandedFolders.has('meetings')) {
      const newExpanded = new Set(expandedFolders);
      newExpanded.add('meetings');
      setExpandedFolders(newExpanded);
    }
  }, [expandedFolders, searchTranscripts]);

  // Combine search results with sidebar items
  const filteredSidebarItems = useMemo(() => {
    if (!searchQuery.trim()) return sidebarItems;

    // If we have search results, highlight matching meetings
    if (searchResults.length > 0) {
      // Get the IDs of meetings that matched in transcripts
      const matchedMeetingIds = new Set(searchResults.map(result => result.id));

      return sidebarItems
        .map(folder => {
          // Always include folders in the results
          if (folder.type === 'folder') {
            if (!folder.children) return folder;

            // Filter children based on search results or title match
            const filteredChildren = folder.children.filter(item => {
              // Include if the meeting ID is in our search results
              if (matchedMeetingIds.has(item.id)) return true;

              // Or if the title matches the search query
              return item.title.toLowerCase().includes(searchQuery.toLowerCase());
            });

            return {
              ...folder,
              children: filteredChildren
            };
          }

          // For non-folder items, check if they match the search
          return (matchedMeetingIds.has(folder.id) ||
            folder.title.toLowerCase().includes(searchQuery.toLowerCase()))
            ? folder : undefined;
        })
        .filter((item): item is SidebarItem => item !== undefined); // Type-safe filter
    } else {
      // Fall back to title-only filtering if no transcript results
      return sidebarItems
        .map(folder => {
          // Always include folders in the results
          if (folder.type === 'folder') {
            if (!folder.children) return folder;

            // Filter children based on search query
            const filteredChildren = folder.children.filter(item =>
              item.title.toLowerCase().includes(searchQuery.toLowerCase())
            );

            return {
              ...folder,
              children: filteredChildren
            };
          }

          // For non-folder items, check if they match the search
          return folder.title.toLowerCase().includes(searchQuery.toLowerCase()) ? folder : undefined;
        })
        .filter((item): item is SidebarItem => item !== undefined); // Type-safe filter
    }
  }, [sidebarItems, searchQuery, searchResults, expandedFolders]);


  const handleDelete = async (itemId: string) => {
    console.log('Deleting item:', itemId);
    const payload = {
      meetingId: itemId
    };

    try {
      const { invoke } = await import('@tauri-apps/api/core');
      await invoke('api_delete_meeting', {
        meetingId: itemId,
      });
      console.log('Meeting deleted successfully');
      const updatedMeetings = meetings.filter((m: CurrentMeeting) => m.id !== itemId);
      setMeetings(updatedMeetings);

      // Track meeting deletion
      Analytics.trackMeetingDeleted(itemId);

      // Show success toast
      toast.success("Meeting deleted successfully", {
        description: "All associated data has been removed"
      });

      // If deleting the active meeting, navigate to home
      if (currentMeeting?.id === itemId) {
        setCurrentMeeting({ id: 'intro-call', title: '+ New Call' });
        router.push('/');
      }
    } catch (error) {
      console.error('Failed to delete meeting:', error);
      toast.error("Failed to delete meeting", {
        description: error instanceof Error ? error.message : String(error)
      });
    }
  };

  const handleDeleteConfirm = () => {
    if (deleteModalState.itemId) {
      handleDelete(deleteModalState.itemId);
    }
    setDeleteModalState({ isOpen: false, itemId: null });
  };

  // Handle modal editing of meeting names
  const handleEditStart = (meetingId: string, currentTitle: string) => {
    setEditModalState({
      isOpen: true,
      meetingId: meetingId,
      currentTitle: currentTitle
    });
    setEditingTitle(currentTitle);
  };

  const handleEditConfirm = async () => {
    const newTitle = editingTitle.trim();
    const meetingId = editModalState.meetingId;

    if (!meetingId) return;

    // Prevent empty titles
    if (!newTitle) {
      toast.error("Meeting title cannot be empty");
      return;
    }

    try {
      await invoke('api_save_meeting_title', {
        meetingId: meetingId,
        title: newTitle,
      });

      // Update local state
      const updatedMeetings = meetings.map((m: CurrentMeeting) =>
        m.id === meetingId ? { ...m, title: newTitle } : m
      );
      setMeetings(updatedMeetings);

      // Update current meeting if it's the one being edited
      if (currentMeeting?.id === meetingId) {
        setCurrentMeeting({ id: meetingId, title: newTitle });
      }

      // Track the edit
      Analytics.trackButtonClick('edit_meeting_title', 'sidebar');

      toast.success("Meeting title updated successfully");

      // Close modal and reset state
      setEditModalState({ isOpen: false, meetingId: null, currentTitle: '' });
      setEditingTitle('');
    } catch (error) {
      console.error('Failed to update meeting title:', error);
      toast.error("Failed to update meeting title", {
        description: error instanceof Error ? error.message : String(error)
      });
    }
  };

  const handleEditCancel = () => {
    setEditModalState({ isOpen: false, meetingId: null, currentTitle: '' });
    setEditingTitle('');
  };

  const toggleFolder = (folderId: string) => {
    // Normal toggle behavior for all folders
    const newExpanded = new Set(expandedFolders);
    if (newExpanded.has(folderId)) {
      newExpanded.delete(folderId);
    } else {
      newExpanded.add(folderId);
    }
    setExpandedFolders(newExpanded);
  };

  // Expose setShowModelSettings to window for Rust tray to call
  useEffect(() => {
    (window as any).openSettings = () => {
      setShowModelSettings(true);
    };

    // Cleanup on unmount
    return () => {
      delete (window as any).openSettings;
    };
  }, []);

  // Find matching transcript snippet for a meeting item
  const findMatchingSnippet = (itemId: string) => {
    if (!searchQuery.trim() || !searchResults.length) return null;
    return searchResults.find(result => result.id === itemId);
  };

  // Lookup of meeting id -> created_at, used for day-grouping headers and the "New" badge
  const meetingCreatedAtById = useMemo(() => {
    const map = new Map<string, string>();
    meetings.forEach((m) => {
      if (m.created_at) map.set(m.id, m.created_at);
    });
    return map;
  }, [meetings]);

  const NEW_BADGE_WINDOW_MS = 5 * 60 * 1000;

  const renderItem = (item: SidebarItem, depth = 0) => {
    const isExpanded = expandedFolders.has(item.id);
    const paddingLeft = `${depth * 12}px`;
    const isActive = item.type === 'file' && currentMeeting?.id === item.id;
    const isMeetingItem = item.id.includes('-') && !item.id.startsWith('intro-call');

    // Check if this item has a matching transcript snippet
    const matchingResult = isMeetingItem ? findMatchingSnippet(item.id) : null;
    const hasTranscriptMatch = !!matchingResult;

    const createdAtStr = isMeetingItem ? meetingCreatedAtById.get(item.id) : undefined;
    const isNew = !!createdAtStr && (Date.now() - new Date(createdAtStr).getTime() < NEW_BADGE_WINDOW_MS);

    if (isCollapsed) return null;

    return (
      <div key={item.id}>
        <div
          className={`flex items-center transition-all duration-150 group ${item.type === 'folder' && depth === 0
            ? 'p-3 text-lg font-semibold h-10 mx-3 mt-3 rounded-lg'
            : `px-2 py-1 my-px rounded-md text-xs ${isActive ? 'bg-accent/10 text-accent font-medium' :
              hasTranscriptMatch ? 'bg-warning/10' : 'hover:bg-muted'
            } cursor-pointer`
            }`}
          style={item.type === 'folder' && depth === 0 ? {} : { paddingLeft }}
          onClick={() => {
            if (item.type === 'folder') {
              toggleFolder(item.id);
            } else {
              setCurrentMeeting({ id: item.id, title: item.title });
              const basePath = item.id.startsWith('intro-call') ? '/' :
                item.id.includes('-') ? `/meeting-details?id=${item.id}` : `/notes/${item.id}`;
              router.push(basePath);
            }
          }}
        >
          {item.type === 'folder' ? (
            <>
              {item.id === 'meetings' ? (
                <Calendar className="w-4 h-4 mr-2" />
              ) : item.id === 'notes' ? (
                <Calendar className="w-4 h-4 mr-2" />
              ) : null}
              <span className={depth === 0 ? "" : "font-medium"}>{item.title}</span>
              <div className="ml-auto">
                {isExpanded ? (
                  <ChevronDown className="w-4 h-4 text-muted-foreground" />
                ) : (
                  <ChevronRight className="w-4 h-4 text-muted-foreground" />
                )}
              </div>
              {searchQuery && item.id === 'meetings' && isSearching && (
                <span className="ml-2 text-xs text-accent animate-pulse">Searching...</span>
              )}
            </>
          ) : (
            <div className="flex flex-col w-full">
              <div className="flex items-center w-full">
                {!isMeetingItem && (
                  <div className="flex-shrink-0 flex items-center justify-center w-4 h-4 rounded-full mr-1 bg-accent/10">
                    <Plus className="w-2.5 h-2.5 text-accent" />
                  </div>
                )}
                <div
                  className="flex-1 min-w-0 overflow-x-auto whitespace-nowrap no-scrollbar"
                  style={{
                    maskImage: 'linear-gradient(to right, black 85%, transparent 100%)',
                    WebkitMaskImage: 'linear-gradient(to right, black 85%, transparent 100%)',
                  }}
                >
                  {item.title}
                </div>
                {isMeetingItem && isNew && (
                  <span className="mono-label !text-[9px] shrink-0 rounded-full bg-accent/10 px-1.5 py-0.5 text-accent">
                    New
                  </span>
                )}
                {isMeetingItem && (
                  <div className="flex items-center gap-1 w-0 group-hover:w-12 shrink-0 overflow-hidden opacity-0 group-hover:opacity-100 transition-all duration-150">
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        handleEditStart(item.id, item.title);
                      }}
                      className="hover:text-accent p-1 rounded-md hover:bg-accent/10 flex-shrink-0"
                      aria-label="Edit meeting title"
                    >
                      <Pencil className="w-3.5 h-3.5" />
                    </button>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        setDeleteModalState({ isOpen: true, itemId: item.id });
                      }}
                      className="hover:text-red-600 p-1 rounded-md hover:bg-red-50 flex-shrink-0"
                      aria-label="Delete meeting"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                )}
              </div>

              {/* Show transcript match snippet if available */}
              {hasTranscriptMatch && (
                <div className="mt-1 text-xs text-muted-foreground bg-warning/10 p-1.5 rounded border border-warning/20 line-clamp-2">
                  <span className="font-medium text-warning">Match:</span> {matchingResult.matchContext}
                </div>
              )}
            </div>
          )}
        </div>
        {item.type === 'folder' && isExpanded && item.children && (
          <div className="ml-1">
            {item.children.map(child => renderItem(child, depth + 1))}
          </div>
        )}
      </div>
    );
  };

  return (
    <div className="fixed top-0 left-0 h-screen z-40">
      <div
        className={`h-screen bg-card border-r shadow-sm flex flex-col overflow-x-hidden transition-all duration-300 ${isCollapsed ? 'w-16' : 'w-64'
          }`}
      >
        {/*  Header with traffic light spacing */}
        <div className="flex-shrink-0 pt-3 flex items-start">

          {/* Title container */}



          <div className="flex-1">
            {!isCollapsed ? (
              <div className="pl-6 pr-3">
                <div className="flex items-center justify-between">
                  <Logo isCollapsed={isCollapsed} className="mb-0" />
                  <button
                    onClick={toggleCollapse}
                    className="p-1 rounded-full hover:bg-muted transition-colors flex-shrink-0"
                    aria-label="Collapse sidebar"
                    title="Collapse sidebar"
                  >
                    <ChevronLeft className="w-5 h-5 text-muted-foreground" />
                  </button>
                </div>
              </div>
            ) : (
              <div className="flex justify-center">
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      onClick={toggleCollapse}
                      className="p-1 rounded-lg hover:bg-muted transition-colors"
                      aria-label="Expand sidebar"
                    >
                      <ChevronRight className="w-5 h-5 text-muted-foreground" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent side="right">
                    <p>Expand sidebar</p>
                  </TooltipContent>
                </Tooltip>
              </div>
            )}
          </div>
        </div>

        {/* Main content - scrollable area */}
        <div className="flex-1 flex flex-col min-h-0">
          {/* Fixed navigation items */}
          <div className="flex-shrink-0">
            {!isCollapsed ? (
              <>
                <div
                  onClick={() => router.push('/')}
                  className="flex items-center px-3 py-1.5 text-sm font-medium text-foreground hover:bg-muted mx-3 mt-1 rounded-lg cursor-pointer"
                >
                  <Home className="w-4 h-4 mr-2" />
                  <span>Home</span>
                </div>
                <div
                  onClick={() => router.push('/transcripts')}
                  className="flex items-center px-3 py-1.5 text-sm font-medium text-foreground hover:bg-muted mx-3 mt-0.5 rounded-lg cursor-pointer"
                >
                  <FileText className="w-4 h-4 mr-2" />
                  <span>Transcripts</span>
                </div>
              </>
            ) : (
              <div className="flex flex-col items-center space-y-2 mt-1">
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      onClick={() => router.push('/')}
                      className={`p-2 rounded-lg transition-colors duration-150 ${pathname === '/' ? 'bg-muted' : 'hover:bg-muted'
                        }`}
                    >
                      <Home className="w-4 h-4 text-foreground" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent side="right">
                    <p>Home</p>
                  </TooltipContent>
                </Tooltip>

                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      onClick={() => router.push('/transcripts')}
                      className={`p-2 rounded-lg transition-colors duration-150 ${pathname === '/transcripts' ? 'bg-muted' : 'hover:bg-muted'
                        }`}
                    >
                      <FileText className="w-4 h-4 text-foreground" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent side="right">
                    <p>Transcripts</p>
                  </TooltipContent>
                </Tooltip>
              </div>
            )}
          </div>

          {/* Content area */}
          <div className="flex-1 flex flex-col min-h-0">
            {/* Meeting Notes folder header - fixed */}
            {!isCollapsed && (
              <div className="flex-shrink-0">
                {filteredSidebarItems.filter(item => item.type === 'folder').map(item => (
                  <div key={item.id}>
                    <div
                      className="flex items-center transition-all duration-150 px-3 py-1.5 text-sm font-medium text-foreground mx-3 mt-0.5 rounded-lg"
                    >
                      <NotebookPen className="w-4 h-4 mr-2 text-foreground" />
                      <span>{item.title}</span>
                      <div className="ml-auto flex items-center gap-1">
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            setIsSearchOpen(prev => {
                              const next = !prev;
                              if (!next && searchQuery) {
                                handleSearchChange('');
                              }
                              return next;
                            });
                          }}
                          className="p-1 rounded-md hover:bg-muted text-muted-foreground"
                          aria-label={isSearchOpen ? 'Close search' : 'Search meetings'}
                        >
                          <SearchIcon className="w-3.5 h-3.5" />
                        </button>
                        <button
                          onClick={() => toggleFolder(item.id)}
                          className="p-1 rounded-md hover:bg-muted text-muted-foreground"
                          aria-label={expandedFolders.has(item.id) ? 'Collapse Meeting Notes' : 'Expand Meeting Notes'}
                        >
                          {expandedFolders.has(item.id) ? (
                            <ChevronDown className="w-4 h-4" />
                          ) : (
                            <ChevronRight className="w-4 h-4" />
                          )}
                        </button>
                      </div>
                    </div>
                    {isSearchOpen && (
                      <div className="mx-3 mt-1">
                        <InputGroup className="h-7 border-0 shadow-none has-[[data-slot=input-group-control]:focus-visible]:ring-0">
                          <InputGroupInput
                            placeholder='Search meetings...'
                            value={searchQuery}
                            onChange={(e) => handleSearchChange(e.target.value)}
                            className="text-xs placeholder:text-xs"
                            autoFocus
                          />
                          <InputGroupAddon className="py-1 pl-2">
                            <SearchIcon className="w-3.5 h-3.5" />
                          </InputGroupAddon>
                          {searchQuery &&
                            <InputGroupAddon align={'inline-end'} className="py-1 pr-2">
                              <InputGroupButton
                                size="icon-xs"
                                onClick={() => handleSearchChange('')}
                              >
                                <X className="w-3.5 h-3.5" />
                              </InputGroupButton>
                            </InputGroupAddon>
                          }
                        </InputGroup>
                      </div>
                    )}
                  </div>
                ))}
              </div>
            )}

            {/* Scrollable meeting items */}
            {!isCollapsed && (
              <div className="flex-1 overflow-y-auto custom-scrollbar min-h-0">
                {filteredSidebarItems
                  .filter(item => item.type === 'folder' && expandedFolders.has(item.id) && item.children)
                  .map(item => {
                    let lastBucket: string | null = null;
                    return (
                      <div key={`${item.id}-children`} className="mx-3">
                        {item.children!.map(child => {
                          const createdAtStr = meetingCreatedAtById.get(child.id);
                          const bucket = createdAtStr ? formatMeetingOneLinerDate(new Date(createdAtStr)) : null;
                          const showHeader = bucket !== null && bucket !== lastBucket;
                          if (showHeader) lastBucket = bucket;

                          return (
                            <React.Fragment key={child.id}>
                              {showHeader && (
                                <div className="mono-label text-muted-foreground px-2 pt-3 pb-1 first:pt-1">
                                  {bucket}
                                </div>
                              )}
                              {renderItem(child, 1)}
                            </React.Fragment>
                          );
                        })}
                      </div>
                    );
                  })}
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        {!isCollapsed ? (
          <div className="flex-shrink-0 p-1.5 border-t border-border">
            {isRecording ? (
              <div className="flex items-center gap-2 rounded-lg px-3 py-1.5">
                <div
                  className={`h-2 w-2 shrink-0 rounded-full ${isPaused ? 'bg-warning' : 'animate-pulse bg-destructive'}`}
                />
                <span className="mono-label flex-1 text-foreground tabular-nums">
                  {formatDuration(Math.floor(activeDuration ?? 0))}
                </span>
                <button
                  onClick={isPaused ? resumeRecording : pauseRecording}
                  disabled={isPausing || isResuming || isStoppingRecording}
                  aria-label={isPaused ? 'Resume recording' : 'Pause recording'}
                  className="rounded-md p-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:opacity-50"
                >
                  {isPaused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
                </button>
                <button
                  onClick={stopRecording}
                  disabled={isStoppingRecording}
                  aria-label="Stop recording"
                  className="rounded-md p-1.5 text-destructive transition-colors hover:bg-destructive/10 disabled:opacity-50"
                >
                  <Square className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : (
              <button
                onClick={handleRecordingToggle}
                className="w-full flex items-center px-3 py-1.5 text-sm font-medium rounded-lg transition-colors text-foreground hover:bg-muted cursor-pointer"
              >
                <Mic className="w-4 h-4 mr-2" />
                <span>Start Recording</span>
              </button>
            )}

            {betaFeatures.importAndRetranscribe && (
              <button
                onClick={() => openImportDialog()}
                className="w-full flex items-center px-3 py-1.5 mt-0.5 text-sm font-medium text-foreground hover:bg-muted rounded-lg transition-colors cursor-pointer"
              >
                <Upload className="w-4 h-4 mr-2" />
                <span>Import Audio</span>
              </button>
            )}

            <button
              onClick={() => router.push('/settings')}
              className="w-full flex items-center px-3 py-1.5 mt-0.5 mb-0.5 text-sm font-medium text-foreground hover:bg-muted rounded-lg transition-colors cursor-pointer"
            >
              <Settings className="w-4 h-4 mr-2" />
              <span>Settings</span>
            </button>
            <Info isCollapsed={isCollapsed} />
            <div className="w-full flex items-center justify-center px-3 py-0.5 text-xs text-muted-foreground">
              v0.4.0
            </div>
          </div>
        ) : (
          <div className="flex-shrink-0 py-2 border-t border-border flex flex-col items-center space-y-2">
            {isRecording ? (
              <div className="flex flex-col items-center gap-1">
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      onClick={isPaused ? resumeRecording : pauseRecording}
                      disabled={isPausing || isResuming || isStoppingRecording}
                      className="p-2 rounded-lg text-muted-foreground hover:bg-muted hover:text-foreground transition-colors duration-150 disabled:opacity-50"
                    >
                      {isPaused ? <Play className="w-4 h-4" /> : <Pause className="w-4 h-4" />}
                    </button>
                  </TooltipTrigger>
                  <TooltipContent side="right">
                    <p>
                      {isPaused ? 'Resume recording' : 'Pause recording'} ·{' '}
                      {formatDuration(Math.floor(activeDuration ?? 0))}
                    </p>
                  </TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      onClick={stopRecording}
                      disabled={isStoppingRecording}
                      className="p-2 rounded-lg text-destructive hover:bg-destructive/10 transition-colors duration-150 disabled:opacity-50"
                    >
                      <Square className="w-4 h-4" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent side="right">
                    <p>Stop recording</p>
                  </TooltipContent>
                </Tooltip>
              </div>
            ) : (
              <Tooltip>
                <TooltipTrigger asChild>
                  <button
                    onClick={handleRecordingToggle}
                    className="p-2 rounded-lg transition-colors duration-150 text-foreground hover:bg-muted cursor-pointer"
                  >
                    <Mic className="w-4 h-4" />
                  </button>
                </TooltipTrigger>
                <TooltipContent side="right">
                  <p>Start Recording</p>
                </TooltipContent>
              </Tooltip>
            )}

            {betaFeatures.importAndRetranscribe && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <button
                    onClick={() => openImportDialog()}
                    className="p-2 rounded-lg transition-colors duration-150 hover:bg-muted"
                  >
                    <Upload className="w-4 h-4 text-foreground" />
                  </button>
                </TooltipTrigger>
                <TooltipContent side="right">
                  <p>Import Audio</p>
                </TooltipContent>
              </Tooltip>
            )}

            <Tooltip>
              <TooltipTrigger asChild>
                <button
                  onClick={() => router.push('/settings')}
                  className={`p-2 rounded-lg transition-colors duration-150 ${pathname === '/settings' ? 'bg-muted' : 'hover:bg-muted'
                    }`}
                >
                  <Settings className="w-4 h-4 text-foreground" />
                </button>
              </TooltipTrigger>
              <TooltipContent side="right">
                <p>Settings</p>
              </TooltipContent>
            </Tooltip>

            <Info isCollapsed={isCollapsed} />
          </div>
        )}
      </div>

      {/* Confirmation Modal for Delete */}
      <ConfirmationModal
        isOpen={deleteModalState.isOpen}
        text="Are you sure you want to delete this meeting? This action cannot be undone."
        onConfirm={handleDeleteConfirm}
        onCancel={() => setDeleteModalState({ isOpen: false, itemId: null })}
      />

      {/* Edit Meeting Title Modal */}
      <Dialog open={editModalState.isOpen} onOpenChange={(open) => {
        if (!open) handleEditCancel();
      }}>
        <DialogContent className="sm:max-w-[425px]">
          <VisuallyHidden>
            <DialogTitle>Edit Meeting Title</DialogTitle>
          </VisuallyHidden>
          <div className="py-4">
            <h3 className="text-lg font-semibold mb-4">Edit Meeting Title</h3>
            <div className="space-y-4">
              <div>
                <label htmlFor="meeting-title" className="block text-sm font-medium text-muted-foreground mb-2">
                  Meeting Title
                </label>
                <input
                  id="meeting-title"
                  type="text"
                  value={editingTitle}
                  onChange={(e) => setEditingTitle(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      handleEditConfirm();
                    } else if (e.key === 'Escape') {
                      handleEditCancel();
                    }
                  }}
                  className="w-full px-3 py-2 border border-input rounded-md focus:outline-none focus:ring-2 focus:ring-accent focus:border-transparent"
                  placeholder="Enter meeting title"
                  autoFocus
                />
              </div>
            </div>
          </div>
          <DialogFooter>
            <button
              onClick={handleEditCancel}
              className="px-4 py-2 text-sm font-medium text-foreground bg-muted hover:bg-border rounded-md transition-colors"
            >
              Cancel
            </button>
            <button
              onClick={handleEditConfirm}
              className="px-4 py-2 text-sm font-medium text-accent-foreground bg-accent hover:bg-accent/90 rounded-md transition-colors"
            >
              Save
            </button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
};

export default Sidebar;
