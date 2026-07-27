import { ReactNode } from 'react';
import { cn } from '@/lib/utils';

interface SettingsGroupProps {
  title?: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  className?: string;
}

/**
 * A titled card that holds a set of related SettingsRow items.
 * One card per group of settings, not one card per setting.
 */
export function SettingsGroup({ title, description, children, className }: SettingsGroupProps) {
  return (
    <div className={className}>
      {title && (
        <div className="mb-3">
          <h3 className="text-sm font-medium text-muted-foreground">{title}</h3>
          {description && <p className="text-sm text-muted-foreground mt-0.5">{description}</p>}
        </div>
      )}
      <div className="rounded-2xl bg-muted border border-border divide-y divide-border overflow-hidden">
        {children}
      </div>
    </div>
  );
}

interface SettingsRowProps {
  title: ReactNode;
  description?: ReactNode;
  control?: ReactNode;
  children?: ReactNode;
  align?: 'center' | 'start';
  className?: string;
}

/**
 * A single row within a SettingsGroup: label + description on the left,
 * an optional control (switch, button, etc.) on the right, and optional
 * free-form content (selects, chips, forms) rendered below the label.
 */
export function SettingsRow({
  title,
  description,
  control,
  children,
  align = 'center',
  className,
}: SettingsRowProps) {
  return (
    <div
      className={cn(
        'flex gap-6 px-4 py-3',
        align === 'center' ? 'items-center justify-between' : 'items-start justify-between',
        className
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-foreground">{title}</div>
        {description && <div className="text-xs text-muted-foreground mt-0.5">{description}</div>}
        {children && <div className="mt-2 text-xs">{children}</div>}
      </div>
      {control && <div className="flex-shrink-0">{control}</div>}
    </div>
  );
}
