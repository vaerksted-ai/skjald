'use client';

import * as ProgressPrimitive from '@radix-ui/react-progress';
import { MODEL_ACTION_LABELS, type ModelAction, type ModelRowSpec } from './modelRows';
import { RowButton, SettingsRow } from './rows';

/**
 * One model in a card: name, "3.1 GB · in use", and the buttons that fit its state (prototype
 * `models`: Remove, Download). The wording and the buttons come from `modelRowSpec`; this only
 * draws them. A download adds a progress bar under the text.
 */
export function ModelRow({
  title,
  spec,
  onAction,
}: {
  title: string;
  spec: ModelRowSpec;
  onAction: (action: ModelAction) => void;
}) {
  return (
    <SettingsRow
      title={title}
      description={spec.problem ? <span className="text-signal">{spec.description}</span> : spec.description}
      control={
        spec.actions.length > 0 && (
          <div className="flex shrink-0 gap-2">
            {spec.actions.map((action) => (
              <RowButton key={action} onClick={() => onAction(action)}>
                {MODEL_ACTION_LABELS[action]}
              </RowButton>
            ))}
          </div>
        )
      }
    >
      {spec.progress !== null && (
        <ProgressPrimitive.Root
          value={Math.round(spec.progress)}
          aria-label={`${title} download`}
          className="mt-2.5 h-1.5 overflow-hidden rounded-full bg-hairline"
        >
          <ProgressPrimitive.Indicator
            className="h-full rounded-full bg-ink transition-[width]"
            style={{ width: `${Math.min(100, Math.max(0, spec.progress))}%` }}
          />
        </ProgressPrimitive.Root>
      )}
    </SettingsRow>
  );
}
