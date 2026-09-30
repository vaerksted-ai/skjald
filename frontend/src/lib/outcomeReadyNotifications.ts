/**
 * "Outcome ready" local notification (design handoff §6). Rust fires it
 * (notifications/outcome_ready.rs) with one of two action categories and the
 * meeting id in `extra`; this module declares those categories and turns a
 * tap into a route.
 */

/** Must match ACTION_TYPE_* / ACTION_* in notifications/outcome_ready.rs. */
export const OUTCOME_READY_OPEN_TYPE = 'outcome-ready-open';
export const OUTCOME_READY_SEND_TYPE_PREFIX = 'outcome-ready-send:';

/** Open only: nothing to send to, or a tag rule already sent it. */
export const OUTCOME_READY_ACTION_TYPES = [
  {
    id: OUTCOME_READY_OPEN_TYPE,
    actions: [{ id: 'open-outcome', title: 'Open', foreground: true }],
  },
];

export interface OutcomeDestination {
  id: string;
  name: string | null;
  url: string;
  enabled: boolean;
}

/**
 * One category per enabled destination - a category's button titles are fixed, so "Send to
 * Notion" needs its own. The core picks one of these ids when it posts the notification
 * (the newest enabled destination, `send_action` in outcome_ready.rs).
 */
export function outcomeReadySendActionTypes(destinations: readonly OutcomeDestination[]) {
  return destinations
    .filter((d) => d.enabled)
    .map((d) => ({
      id: `${OUTCOME_READY_SEND_TYPE_PREFIX}${d.id}`,
      actions: [
        { id: 'open-outcome', title: 'Open', foreground: true },
        { id: 'send', title: `Send to ${d.name?.trim() || d.url}`, foreground: true },
      ],
    }));
}

/**
 * The route for a tap on an outcome-ready notification, or null if the event
 * is not one. A tap on the notification itself opens the Outcome tab.
 */
export function outcomeReadyRoute(event: {
  actionId: string;
  notification?: { extra?: Record<string, unknown> };
}): string | null {
  const extra = event.notification?.extra ?? {};
  if (extra.kind !== 'outcome_ready' || typeof extra.meetingId !== 'string') return null;
  const base = `/meeting-details?id=${encodeURIComponent(extra.meetingId)}`;
  switch (event.actionId) {
    case 'send':
      return `${base}&tab=outcome&send=1`;
    default:
      return `${base}&tab=outcome`;
  }
}
