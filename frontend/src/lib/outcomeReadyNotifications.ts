/**
 * "Outcome ready" local notification (design handoff §6). Rust fires it
 * (notifications/outcome_ready.rs) with one of two action categories and the
 * meeting id in `extra`; this module declares those categories and turns a
 * tap into a route.
 */

/** Must match ACTION_TYPE_* / ACTION_* in notifications/outcome_ready.rs. */
export const OUTCOME_READY_ACTION_TYPES = [
  {
    id: 'outcome-ready-send',
    actions: [
      { id: 'open-outcome', title: 'Open outcome', foreground: true },
      { id: 'send', title: 'Send…', foreground: true },
    ],
  },
  {
    id: 'outcome-ready-sent',
    actions: [
      { id: 'open-outcome', title: 'Open outcome', foreground: true },
      { id: 'read-transcript', title: 'Read transcript', foreground: true },
    ],
  },
];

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
    case 'read-transcript':
      return `${base}&tab=transcript`;
    default:
      return `${base}&tab=outcome`;
  }
}
