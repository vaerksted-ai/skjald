import { ReactNode } from 'react';
import { cn } from '@/lib/utils';

interface SettingsGroupProps {
  title?: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  className?: string;
}

/**
 * A titled, flat list of related SettingsRow items: a mono-label section header over a
 * column of hairline-divided rows - the grouped-list language from the iOS design (see
 * IosSettingsScreen), used identically on desktop and iPhone rather than desktop getting
 * its own boxed-card treatment.
 */
export function SettingsGroup({ title, description, children, className }: SettingsGroupProps) {
  return (
    <div className={className}>
      {title && <div className="mono-label pb-2 text-muted-foreground">{title}</div>}
      {description && (
        <p className="mb-3 font-serif text-[0.9375rem] leading-relaxed text-muted-foreground">
          {description}
        </p>
      )}
      <div>{children}</div>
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
 * A single row within a SettingsGroup: label + description on the left, an optional
 * control (switch, button, etc.) on the right, and optional free-form content (selects,
 * chips, forms) rendered below the label.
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
        'flex gap-4 border-t border-border py-4',
        align === 'center' ? 'items-center justify-between' : 'items-start justify-between',
        className
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="text-[1rem] font-semibold tracking-[-0.01em] text-foreground">{title}</div>
        {description && (
          <div className="mt-[3px] text-[0.8438rem] leading-snug text-muted-foreground">{description}</div>
        )}
        {children && <div className="mt-2">{children}</div>}
      </div>
      {control && <div className="flex-shrink-0">{control}</div>}
    </div>
  );
}
