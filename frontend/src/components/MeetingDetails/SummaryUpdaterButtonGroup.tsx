"use client";

import { Button } from '@/components/ui/button';
import { ButtonGroup } from '@/components/ui/button-group';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import { Copy, Save, Loader2, Search, FolderOpen } from 'lucide-react';
import Analytics from '@/lib/analytics';

interface SummaryUpdaterButtonGroupProps {
  isSaving: boolean;
  isDirty: boolean;
  onSave: () => Promise<void>;
  onCopy: () => Promise<void>;
  onFind?: () => void;
  onOpenFolder: () => Promise<void>;
  hasSummary: boolean;
}

export function SummaryUpdaterButtonGroup({
  isSaving,
  isDirty,
  onSave,
  onCopy,
  onFind,
  onOpenFolder,
  hasSummary
}: SummaryUpdaterButtonGroupProps) {
  return (
    <TooltipProvider>
      <ButtonGroup>
        {/* Save button */}
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="outline"
              size="icon"
              className={`${isDirty ? 'bg-green-200' : ""}`}
              aria-label={isSaving ? "Saving" : "Save Changes"}
              onClick={() => {
                Analytics.trackButtonClick('save_changes', 'meeting_details');
                onSave();
              }}
              disabled={isSaving}
            >
              {isSaving ? <Loader2 className="animate-spin" /> : <Save />}
            </Button>
          </TooltipTrigger>
          <TooltipContent>
            <p>{isSaving ? "Saving..." : "Save Changes"}</p>
          </TooltipContent>
        </Tooltip>

        {/* Copy button */}
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="outline"
              size="icon"
              aria-label="Copy Summary"
              onClick={() => {
                Analytics.trackButtonClick('copy_summary', 'meeting_details');
                onCopy();
              }}
              disabled={!hasSummary}
              className="cursor-pointer"
            >
              <Copy />
            </Button>
          </TooltipTrigger>
          <TooltipContent>
            <p>Copy Summary</p>
          </TooltipContent>
        </Tooltip>

        {/* Find button */}
        {/* {onFind && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="outline"
                size="sm"
                aria-label="Find in Summary"
                onClick={() => {
                  Analytics.trackButtonClick('find_in_summary', 'meeting_details');
                  onFind();
                }}
                disabled={!hasSummary}
                className="cursor-pointer"
              >
                <Search />
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              <p>Find in Summary</p>
            </TooltipContent>
          </Tooltip>
        )} */}
      </ButtonGroup>
    </TooltipProvider>
  );
}
