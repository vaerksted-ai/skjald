'use client';

import React, { useId } from 'react';
import * as ProgressPrimitive from '@radix-ui/react-progress';
import { RadioGroup } from 'radix-ui';
import { Check, ChevronLeft, ChevronRight } from 'lucide-react';
import { Switch } from '@/components/ui/switch';
import { cn } from '@/lib/utils';
import { meterIsNearLimit } from './model';

/**
 * Settings row primitives (design handoff v5, "More screens": switch, radio, segmented,
 * chips, value, text input, button, path and meter). One set for iPhone, iPad and Mac.
 * Every interactive control has a 44 px hit area, drawn with an invisible ::before/::after
 * so the look stays the prototype's.
 *
 * Composition: text is flat on the ground (README section 1). A `SettingsCard` is a pink
 * mono eyebrow over a list of rows between hairline rules; the card draws the rules, so
 * rows never draw their own borders. Glass appears only on the things that float: buttons,
 * the segmented control and the status card.
 */

/** Mono eyebrow over a card or a list (prototype: 10.5, 0.14em, ink-muted). */
export function SettingsEyebrow({ children, className }: { children: React.ReactNode; className?: string }) {
  return (
    <div className={cn('pb-1.5 pt-1 font-mono text-eyebrow uppercase text-pink', className)}>{children}</div>
  );
}

/**
 * A group: eyebrow title, an optional one-paragraph description, then the
 * rounded card its rows sit in. Titleless cards are fine.
 */
export function SettingsCard({
  title,
  description,
  children,
  className,
}: {
  title?: React.ReactNode;
  description?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <section className={cn('mb-6', className)}>
      {title && <SettingsEyebrow>{title}</SettingsEyebrow>}
      {description && (
        <p className="pb-2.5 text-[0.8125rem] leading-[1.5] text-dim [text-wrap:pretty]">{description}</p>
      )}
      <div className="divide-y divide-rule border-y border-rule">
        {children}
      </div>
    </section>
  );
}

const ROW_TITLE = 'text-row-title text-fg';
const ROW_DESCRIPTION = 'mt-[3px] text-[0.8125rem] leading-[1.45] text-ink-muted [text-wrap:pretty]';

export interface SettingsRowProps {
  title?: React.ReactNode;
  description?: React.ReactNode;
  /** Right-hand side: a switch, value, input or button. Wraps under the text if it does not fit. */
  control?: React.ReactNode;
  /** Below the text, inside the row: chips, a path, a meter. */
  children?: React.ReactNode;
  /** Ids for aria-labelledby / aria-describedby on the row's own control. */
  titleId?: string;
  descriptionId?: string;
  className?: string;
}

/** The base row: padding 15px 0, title 16/600, description 13 in muted. */
export function SettingsRow({
  title,
  description,
  control,
  children,
  titleId,
  descriptionId,
  className,
}: SettingsRowProps) {
  return (
    <div className={cn('flex min-h-11 flex-wrap items-start gap-x-4 gap-y-2.5 py-[15px]', className)}>
      <div className="min-w-0 flex-1 basis-[140px]">
        {title && (
          <div id={titleId} className={ROW_TITLE}>
            {title}
          </div>
        )}
        {description && (
          <div id={descriptionId} className={ROW_DESCRIPTION}>
            {description}
          </div>
        )}
        {children}
      </div>
      {control}
    </div>
  );
}

/**
 * A switch. Controlled (`checked` + `onCheckedChange`) or uncontrolled
 * (`defaultChecked`). The text is the switch's label, so tapping it toggles.
 */
export function SwitchRow({
  title,
  description,
  checked,
  defaultChecked,
  onCheckedChange,
  disabled,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  checked?: boolean;
  defaultChecked?: boolean;
  onCheckedChange?: (checked: boolean) => void;
  disabled?: boolean;
  className?: string;
}) {
  const id = useId();
  const descriptionId = `${id}-d`;
  return (
    <div className={cn('flex min-h-11 items-start gap-4 py-[15px]', className)}>
      <label htmlFor={id} className="min-w-0 flex-1 cursor-pointer">
        <span className={cn('block', ROW_TITLE)}>{title}</span>
        {description && (
          <span id={descriptionId} className={cn('block', ROW_DESCRIPTION)}>
            {description}
          </span>
        )}
      </label>
      <Switch
        id={id}
        size="md"
        checked={checked}
        defaultChecked={defaultChecked}
        onCheckedChange={onCheckedChange}
        disabled={disabled}
        aria-describedby={description ? descriptionId : undefined}
        className="mt-px"
      />
    </div>
  );
}

export interface ChipOption {
  value: string;
  label: string;
}

/**
 * Options as chips, one selectable: a radio group, so arrow keys move and
 * select and Tab enters the group once. Controlled (`value`) or uncontrolled
 * (`defaultValue`).
 */
export function ChipsRow({
  title,
  description,
  options,
  value,
  defaultValue,
  onValueChange,
  disabled,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  options: readonly ChipOption[];
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  disabled?: boolean;
  className?: string;
}) {
  const id = useId();
  return (
    <SettingsRow title={title} description={description} titleId={`${id}-t`} className={className}>
      <RadioGroup.Root
        aria-labelledby={`${id}-t`}
        value={value}
        defaultValue={defaultValue}
        onValueChange={onValueChange}
        disabled={disabled}
        orientation="horizontal"
        loop
        className="mt-2.5 flex flex-wrap gap-[7px]"
      >
        {options.map((option) => (
          <RadioGroup.Item
            key={option.value}
            value={option.value}
            className={cn(
              'press relative rounded-full border-[0.5px] px-3.5 py-2 text-[0.875rem] font-semibold transition-colors before:absolute before:inset-x-0 before:-inset-y-[7px] before:content-[""]',
              'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background',
              'border-glass-edge bg-glass text-ink-secondary hover:border-ink-muted',
              'data-[state=checked]:border-pink data-[state=checked]:bg-pink/10 data-[state=checked]:text-fg',
              'disabled:pointer-events-none disabled:opacity-50',
            )}
          >
            {option.label}
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
    </SettingsRow>
  );
}

/** A right-aligned value (13.5, ink-secondary). */
function RowValue({ children }: { children: React.ReactNode }) {
  return <span className="ml-auto max-w-[220px] shrink-0 text-right text-[0.8438rem] text-ink-secondary">{children}</span>;
}

/**
 * A label with its current value. With `onPress` the whole row is a button and
 * shows a chevron (a sub-page or a picker); without, it only reads.
 */
export function ValueRow({
  title,
  description,
  value,
  onPress,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  value?: React.ReactNode;
  onPress?: () => void;
  className?: string;
}) {
  if (!onPress) {
    return (
      <SettingsRow
        title={title}
        description={description}
        control={value != null && <RowValue>{value}</RowValue>}
        className={className}
      />
    );
  }
  return (
    <button
      type="button"
      onClick={onPress}
      className={cn(
        'flex min-h-11 w-full flex-wrap items-start gap-x-4 gap-y-1 py-[15px] text-left transition-colors hover:text-cyan',
        className,
      )}
    >
      <span className="min-w-0 flex-[1_1_6rem]">
        <span className={cn('block', ROW_TITLE)}>{title}</span>
        {description && <span className={cn('block', ROW_DESCRIPTION)}>{description}</span>}
      </span>
      {value != null && <RowValue>{value}</RowValue>}
      <ChevronRight aria-hidden className="mt-0.5 h-4 w-4 shrink-0 text-ink-muted" strokeWidth={2} />
    </button>
  );
}

/**
 * A text field, with an optional action beside it ("Add"). Always controlled.
 * Desk: 34 px, radius 10, 210 wide. iPhone: 46 px, radius 13, on its own line.
 */
export function InputRow({
  title,
  description,
  value,
  onChange,
  placeholder,
  type = 'text',
  mono = false,
  disabled,
  onEnter,
  action,
  label,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  type?: 'text' | 'url' | 'password' | 'email';
  mono?: boolean;
  disabled?: boolean;
  onEnter?: () => void;
  action?: { label: string; onClick: () => void; disabled?: boolean };
  /** Accessible name when it should differ from the title. */
  label?: string;
  className?: string;
}) {
  return (
    <SettingsRow
      title={title}
      description={description}
      className={className}
      control={
        <div className="flex w-[300px] items-start gap-2.5 [.ios-shell_&]:w-full">
          <input
            type={type}
            value={value}
            onChange={(e) => onChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') onEnter?.();
            }}
            placeholder={placeholder}
            aria-label={label ?? title}
            disabled={disabled}
            autoCapitalize={mono || type === 'email' ? 'off' : undefined}
            autoCorrect={mono || type === 'email' ? 'off' : undefined}
            spellCheck={mono ? false : undefined}
            className={cn(
              'min-h-[34px] py-1 min-w-0 flex-1 rounded-[10px] border-[0.5px] border-glass-edge bg-glass px-[11px] text-[0.8438rem] text-fg placeholder:text-dim',
              'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50',
              '[.ios-shell_&]:h-[46px] [.ios-shell_&]:rounded-[13px] [.ios-shell_&]:px-3.5 [.ios-shell_&]:text-[1rem]',
              mono && 'font-mono text-[0.8125rem]',
            )}
          />
          {action && (
            <RowButton onClick={action.onClick} disabled={action.disabled} className="[.ios-shell_&]:mt-0.5">
              {action.label}
            </RowButton>
          )}
        </div>
      }
    />
  );
}

/**
 * The row action button (Edit, Manage, Add): a glass pill with cyan text (README: cyan is the
 * secondary emphasis). `destructive` is the solid pink fill with white text (README: pink CTA); it uses `pink-solid`, which clears 4.5:1 in dark too.
 */
export function RowButton({
  children,
  onClick,
  variant = 'default',
  disabled,
  className,
}: {
  children: React.ReactNode;
  onClick?: () => void;
  variant?: 'default' | 'destructive';
  disabled?: boolean;
  className?: string;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={cn(
        'press relative shrink-0 whitespace-nowrap px-[15px] py-[8px] text-[0.8125rem] font-semibold transition-colors before:absolute before:inset-x-0 before:-inset-y-[6px] before:content-[""]',
        'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background',
        'disabled:pointer-events-none disabled:opacity-50',
        variant === 'destructive'
          ? 'rounded-full bg-pink-solid text-on-sunset hover:bg-pink-solid/90'
          : 'glass text-cyan hover:border-cyan/60',
        className,
      )}
    >
      {children}
    </button>
  );
}

/** A row whose control is one action button. */
export function ButtonRow({
  title,
  description,
  actionLabel,
  onAction,
  variant,
  disabled,
  children,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  actionLabel: string;
  onAction: () => void;
  variant?: 'default' | 'destructive';
  disabled?: boolean;
  /** Below the text, as in SettingsRow. */
  children?: React.ReactNode;
  className?: string;
}) {
  return (
    <SettingsRow
      title={title}
      description={description}
      className={className}
      control={
        <RowButton onClick={onAction} variant={variant} disabled={disabled}>
          {actionLabel}
        </RowButton>
      }
    >
      {children}
    </SettingsRow>
  );
}

/**
 * A file location in mono (11, ink-muted) with one or two actions beside it
 * ("Show in Finder", "Change").
 */
export function PathRow({
  title,
  description,
  path,
  actions,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  path: string;
  actions?: readonly { label: string; onClick: () => void; disabled?: boolean }[];
  className?: string;
}) {
  return (
    <SettingsRow
      title={title}
      description={description}
      className={className}
      control={
        actions?.length ? (
          <div className="flex shrink-0 gap-2">
            {actions.map((a) => (
              <RowButton key={a.label} onClick={a.onClick} disabled={a.disabled}>
                {a.label}
              </RowButton>
            ))}
          </div>
        ) : undefined
      }
    >
      <div className="mt-2 break-all font-mono text-[0.75rem] leading-[1.45] text-ink-muted">{path}</div>
    </SettingsRow>
  );
}

/**
 * A quota: value on the right ("41 200 of 100 000"), a 6 px bar under the
 * text. `fraction` is 0 to 1. From 80% the note switches to
 * `nearLimitDescription` (README, Plan).
 */
export function MeterRow({
  title,
  description,
  nearLimitDescription,
  value,
  fraction,
  className,
}: {
  title: string;
  description?: React.ReactNode;
  nearLimitDescription?: React.ReactNode;
  value: React.ReactNode;
  fraction: number;
  className?: string;
}) {
  const clamped = Math.min(1, Math.max(0, fraction));
  const note = meterIsNearLimit(clamped) && nearLimitDescription ? nearLimitDescription : description;
  return (
    <SettingsRow title={title} description={note} control={<RowValue>{value}</RowValue>} className={className}>
      <ProgressPrimitive.Root
        value={Math.round(clamped * 100)}
        aria-label={title}
        className="mt-2.5 h-1.5 overflow-hidden rounded-full bg-hairline"
      >
        <ProgressPrimitive.Indicator
          className="h-full rounded-full bg-sunset transition-[width]"
          style={{ width: `${clamped * 100}%` }}
        />
      </ProgressPrimitive.Root>
    </SettingsRow>
  );
}

/** The accent "‹ Parent" link at the top of a sub-page on iPad and Mac. */
export function BackLink({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="-mt-2 mb-3 flex min-h-11 items-center gap-1.5 text-[0.875rem] font-semibold text-accent transition-colors hover:text-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <ChevronLeft aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
      <span>{label}</span>
    </button>
  );
}

/**
 * A page's body: a column of SettingsCards. The shells put the visible title
 * in their header, so the title here is the heading screen readers land on.
 */
export function SettingsPage({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div>
      <h1 className="sr-only">{title}</h1>
      {children}
    </div>
  );
}

/** The serif lede at the top of a Settings page (prototype: 17 / 1.5, muted). */
export function SettingsIntro({ children, className }: { children: React.ReactNode; className?: string }) {
  return (
    <p className={cn('mb-6 font-serif text-[1.0625rem] leading-[1.5] text-ink-muted [text-wrap:pretty]', className)}>
      {children}
    </p>
  );
}

/** The small note under a group (13 / 1.5, dim). */
export function SettingsNote({ children, className }: { children: React.ReactNode; className?: string }) {
  return <p className={cn('mt-3 text-[0.8125rem] leading-[1.5] text-dim [text-wrap:pretty]', className)}>{children}</p>;
}

/**
 * A glass pill of options, one selected (the prototype's retention control). A radio group:
 * arrow keys move and select. The selected option is a raised `seg-on` pill.
 */
export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onValueChange,
  disabled,
  className,
}: {
  label: string;
  options: readonly { value: T; label: string }[];
  value: T | undefined;
  onValueChange: (value: T) => void;
  disabled?: boolean;
  className?: string;
}) {
  return (
    <RadioGroup.Root
      aria-label={label}
      value={value}
      onValueChange={(v) => onValueChange(v as T)}
      disabled={disabled}
      orientation="horizontal"
      loop
      className={cn('glass flex gap-1.5 p-[3px]', className)}
    >
      {options.map((option) => (
        <RadioGroup.Item
          key={option.value}
          value={option.value}
          className={cn(
            'press relative min-h-9 py-1 flex-1 rounded-full text-[0.8125rem] font-semibold text-ink-muted transition-colors before:absolute before:inset-x-0 before:-inset-y-1 before:content-[""]',
            'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            'data-[state=checked]:bg-seg-on data-[state=checked]:text-fg disabled:opacity-50',
          )}
        >
          {option.label}
        </RadioGroup.Item>
      ))}
    </RadioGroup.Root>
  );
}

/**
 * A list of choices, one selected, each a row with a pink radio on the right (prototype
 * "Notes written in"). A radio group, so arrow keys move and Tab enters once.
 */
export function RadioListRows({
  label,
  options,
  value,
  onValueChange,
  disabled,
}: {
  label: string;
  options: readonly { value: string; label: string; description?: string }[];
  value: string | undefined;
  onValueChange: (value: string) => void;
  disabled?: boolean;
}) {
  return (
    <RadioGroup.Root
      aria-label={label}
      value={value}
      onValueChange={onValueChange}
      disabled={disabled}
      loop
      className="divide-y divide-rule border-y border-rule"
    >
      {options.map((option) => (
        <RadioGroup.Item
          key={option.value}
          value={option.value}
          className="group flex min-h-11 w-full items-center gap-3.5 py-[15px] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
        >
          <span className="min-w-0 flex-1">
            <span className={cn('block', ROW_TITLE)}>{option.label}</span>
            {option.description && <span className={cn('block', ROW_DESCRIPTION)}>{option.description}</span>}
          </span>
          <span
            aria-hidden
            className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full border-[1.5px] border-glass-edge text-on-sunset group-data-[state=checked]:border-pink group-data-[state=checked]:bg-pink"
          >
            <Check className="hidden h-[11px] w-[11px] group-data-[state=checked]:block" strokeWidth={3} />
          </span>
        </RadioGroup.Item>
      ))}
    </RadioGroup.Root>
  );
}
