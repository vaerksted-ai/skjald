import { ReactNode } from 'react';
import { cn } from '@/lib/utils';
import { useIsIOSPhone } from '@/hooks/usePlatform';

interface SettingsGroupProps {
  title?: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  className?: string;
}

/**
 * A titled card that holds a set of related SettingsRow items.
 * One card per group of settings, not one card per setting.
 *
 * On iPhone this instead renders as a flat, mono-label-headed list group - matching
 * the native grouped-list language already used by IosSettingsScreen/IosCalendarScreen
 * - rather than desktop's rounded card. Callers don't need to know which they get;
 * SettingsRow below switches to match.
 */
export function SettingsGroup({ title, description, children, className }: SettingsGroupProps) {
  const isIOSPhone = useIsIOSPhone();

  if (isIOSPhone) {
    return (
      <div className={className}>
        {title && <div className="mono-label pb-2 text-muted-foreground">{title}</div>}
        {description && (
          <p className="mb-3 font-serif text-[15px] leading-relaxed text-muted-foreground">
            {description}
          </p>
        )}
        <div>{children}</div>
      </div>
    );
  }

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
  const isIOSPhone = useIsIOSPhone();

  if (isIOSPhone) {
    return (
      <div
        className={cn(
          'flex gap-4 border-t border-border py-4',
          align === 'center' ? 'items-center justify-between' : 'items-start justify-between',
          className
        )}
      >
        <div className="min-w-0 flex-1">
          <div className="text-[16px] font-semibold tracking-[-0.01em] text-foreground">{title}</div>
          {description && (
            <div className="mt-[3px] text-[13.5px] leading-snug text-muted-foreground">{description}</div>
          )}
          {children && <div className="mt-2">{children}</div>}
        </div>
        {control && <div className="flex-shrink-0">{control}</div>}
      </div>
    );
  }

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
