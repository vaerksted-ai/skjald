import { cn } from '@/lib/utils';
import { PLAN_PREVIEW_LABEL } from '../plan';

/**
 * Says the plan on screen is the local stand-in, not a service. Shown wherever
 * `localDevPlanService` is in use, so nobody mistakes it for real billing.
 */
export function PlanPreviewLabel({ className }: { className?: string }) {
  return <p className={cn('font-mono text-eyebrow uppercase text-ink-muted', className)}>{PLAN_PREVIEW_LABEL}</p>;
}
