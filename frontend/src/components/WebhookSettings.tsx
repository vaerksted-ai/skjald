import { useState, useEffect, useCallback } from 'react';
import { toast } from 'sonner';
import { cn } from '@/lib/utils';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { Button } from './ui/button';
import { Input } from './ui/input';
import { Label } from './ui/label';
import { Textarea } from './ui/textarea';
import { Switch } from './ui/switch';
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogFooter,
} from './ui/dialog';
import {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
} from './ui/dropdown-menu';
import { MoreVertical, Plus, RefreshCw, Send, Trash2, Pencil, History, Copy } from 'lucide-react';
import {
  webhookService,
  Webhook,
  WebhookDelivery,
  WebhookPayloadMode,
  WEBHOOK_EVENT_TYPES,
} from '@/services/webhookService';
import { confirmAction } from '@/lib/confirmAction';

const EVENT_TYPE_LABELS: Record<string, string> = {
  'transcription.completed': 'Transcription completed',
};

function formatEventType(eventType: string): string {
  return EVENT_TYPE_LABELS[eventType] ?? eventType;
}

function parseEventTypes(json: string): string[] {
  try {
    const parsed = JSON.parse(json);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

interface WebhookFormState {
  url: string;
  description: string;
  eventTypes: string[];
  payloadMode: WebhookPayloadMode;
}

const emptyForm: WebhookFormState = {
  url: '',
  description: '',
  eventTypes: [...WEBHOOK_EVENT_TYPES],
  payloadMode: 'metadata_only',
};

export function WebhookSettings() {
  const isIOSPhone = useIsIOSPhone();
  const [webhooks, setWebhooks] = useState<Webhook[]>([]);
  const [loading, setLoading] = useState(true);
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<WebhookFormState>(emptyForm);
  const [saving, setSaving] = useState(false);
  const [historyWebhook, setHistoryWebhook] = useState<Webhook | null>(null);

  const loadWebhooks = useCallback(async () => {
    try {
      const data = await webhookService.listWebhooks();
      setWebhooks(data);
    } catch (err) {
      console.error('Error loading webhooks:', err);
      toast.error('Failed to load webhooks');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadWebhooks();
  }, [loadWebhooks]);

  const openCreateForm = () => {
    setEditingId(null);
    setForm(emptyForm);
    setFormOpen(true);
  };

  const openEditForm = (webhook: Webhook) => {
    setEditingId(webhook.id);
    setForm({
      url: webhook.url,
      description: webhook.description ?? '',
      eventTypes: parseEventTypes(webhook.event_types),
      payloadMode: webhook.payload_mode,
    });
    setFormOpen(true);
  };

  const toggleEventType = (eventType: string) => {
    setForm((prev) => ({
      ...prev,
      eventTypes: prev.eventTypes.includes(eventType)
        ? prev.eventTypes.filter((t) => t !== eventType)
        : [...prev.eventTypes, eventType],
    }));
  };

  const handleSave = async () => {
    if (!form.url.trim()) {
      toast.error('Webhook URL is required');
      return;
    }
    if (form.eventTypes.length === 0) {
      toast.error('Select at least one event type');
      return;
    }

    setSaving(true);
    try {
      if (editingId) {
        await webhookService.updateWebhook(
          editingId,
          form.url.trim(),
          form.description.trim() || null,
          form.eventTypes,
          form.payloadMode
        );
        toast.success('Webhook updated');
      } else {
        await webhookService.createWebhook(
          form.url.trim(),
          form.description.trim() || null,
          form.eventTypes,
          form.payloadMode
        );
        toast.success('Webhook created');
      }
      setFormOpen(false);
      await loadWebhooks();
    } catch (err) {
      console.error('Error saving webhook:', err);
      toast.error(`Failed to save webhook: ${err}`);
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (webhook: Webhook) => {
    if (!(await confirmAction(`Delete webhook for ${webhook.url}? This cannot be undone.`, { okLabel: 'Delete' }))) return;
    try {
      await webhookService.deleteWebhook(webhook.id);
      toast.success('Webhook deleted');
      await loadWebhooks();
    } catch (err) {
      console.error('Error deleting webhook:', err);
      toast.error('Failed to delete webhook');
    }
  };

  const handleToggle = async (webhook: Webhook, enabled: boolean) => {
    setWebhooks((prev) => prev.map((w) => (w.id === webhook.id ? { ...w, enabled } : w)));
    try {
      await webhookService.toggleWebhook(webhook.id, enabled);
    } catch (err) {
      console.error('Error toggling webhook:', err);
      toast.error('Failed to update webhook');
      await loadWebhooks();
    }
  };

  const handleRegenerateSecret = async (webhook: Webhook) => {
    if (
      !(await confirmAction(
        'Regenerate the signing secret for this webhook? Any existing integration using the old secret will need to be updated.',
        { okLabel: 'Regenerate' }
      ))
    )
      return;
    try {
      const newSecret = await webhookService.regenerateSecret(webhook.id);
      toast.success('Secret regenerated', {
        description: `New secret: ${newSecret} (copied to clipboard). It will not be shown again.`,
      });
      await navigator.clipboard.writeText(newSecret).catch(() => {});
      await loadWebhooks();
    } catch (err) {
      console.error('Error regenerating secret:', err);
      toast.error('Failed to regenerate secret');
    }
  };

  const handleSendTestPing = async (webhook: Webhook) => {
    try {
      await webhookService.sendTestPing(webhook.id);
      toast.success('Test ping sent', {
        description: 'Check the delivery history for the result.',
      });
    } catch (err) {
      console.error('Error sending test ping:', err);
      toast.error('Failed to send test ping');
    }
  };

  const copySecret = async (secret: string) => {
    try {
      await navigator.clipboard.writeText(secret);
      toast.success('Secret copied to clipboard');
    } catch {
      toast.error('Failed to copy secret');
    }
  };

  return (
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between">
        <p className="text-xs text-muted-foreground">
          Get notified when Skjald events happen, like a finished transcription.
        </p>
        <Button type="button" size="sm" onClick={openCreateForm}>
          <Plus className="h-4 w-4" />
          Add webhook
        </Button>
      </div>

      {loading ? (
        <p className="text-sm text-muted-foreground">Loading webhooks...</p>
      ) : webhooks.length === 0 ? (
        <p
          className={cn(
            'text-sm text-muted-foreground border border-dashed border-border p-4 text-center',
            isIOSPhone ? 'rounded-2xl' : 'rounded-md'
          )}
        >
          No webhooks configured yet.
        </p>
      ) : (
        <div className="space-y-2">
          {webhooks.map((webhook) => (
            <div
              key={webhook.id}
              className={cn(
                'border-border',
                isIOSPhone ? 'rounded-2xl border bg-muted/40 p-4' : 'border rounded-md p-3'
              )}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0 flex-1">
                  <span className="text-sm font-medium text-foreground break-all">{webhook.url}</span>
                  {webhook.description && (
                    <p className="text-xs text-muted-foreground mt-0.5">{webhook.description}</p>
                  )}
                  <div className="flex items-center gap-1 flex-wrap mt-1.5">
                    {parseEventTypes(webhook.event_types).map((eventType) => (
                      <span
                        key={eventType}
                        className="inline-flex items-center rounded-full bg-blue-50 px-2 py-0.5 text-xs font-medium text-blue-700"
                      >
                        {formatEventType(eventType)}
                      </span>
                    ))}
                    {webhook.payload_mode === 'full_content' && (
                      <span className="inline-flex items-center rounded-full bg-amber-50 px-2 py-0.5 text-xs font-medium text-amber-700">
                        Full content
                      </span>
                    )}
                  </div>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  <Switch
                    checked={webhook.enabled}
                    onCheckedChange={(checked) => handleToggle(webhook, checked)}
                  />
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="ghost" size="icon">
                        <MoreVertical className="h-4 w-4" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem onClick={() => openEditForm(webhook)}>
                        <Pencil className="h-4 w-4" /> Edit
                      </DropdownMenuItem>
                      <DropdownMenuItem onClick={() => handleSendTestPing(webhook)}>
                        <Send className="h-4 w-4" /> Send test ping
                      </DropdownMenuItem>
                      <DropdownMenuItem onClick={() => setHistoryWebhook(webhook)}>
                        <History className="h-4 w-4" /> Delivery history
                      </DropdownMenuItem>
                      <DropdownMenuItem onClick={() => copySecret(webhook.secret)}>
                        <Copy className="h-4 w-4" /> Copy secret
                      </DropdownMenuItem>
                      <DropdownMenuItem onClick={() => handleRegenerateSecret(webhook)}>
                        <RefreshCw className="h-4 w-4" /> Regenerate secret
                      </DropdownMenuItem>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem
                        onClick={() => handleDelete(webhook)}
                        className="text-red-600 focus:text-red-600"
                      >
                        <Trash2 className="h-4 w-4" /> Delete
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Add/Edit Dialog */}
      <Dialog open={formOpen} onOpenChange={setFormOpen}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>{editingId ? 'Edit webhook' : 'Add webhook'}</DialogTitle>
          </DialogHeader>

          <div className="space-y-4">
            <div>
              <Label htmlFor="webhook-url" className="block mb-1">
                Endpoint URL
              </Label>
              <Input
                id="webhook-url"
                placeholder="https://example.com/webhooks/skjald"
                value={form.url}
                onChange={(e) => setForm((prev) => ({ ...prev, url: e.target.value }))}
              />
            </div>

            <div>
              <Label htmlFor="webhook-description" className="block mb-1">
                Description (optional)
              </Label>
              <Textarea
                id="webhook-description"
                placeholder="What is this webhook for?"
                value={form.description}
                onChange={(e) => setForm((prev) => ({ ...prev, description: e.target.value }))}
              />
            </div>

            <div>
              <Label className="block mb-1">Events</Label>
              <div className="space-y-1.5">
                {WEBHOOK_EVENT_TYPES.map((eventType) => (
                  <label key={eventType} className="flex items-center gap-2 text-sm text-muted-foreground">
                    <input
                      type="checkbox"
                      className="h-4 w-4 rounded border-input text-blue-600 focus:ring-blue-500"
                      checked={form.eventTypes.includes(eventType)}
                      onChange={() => toggleEventType(eventType)}
                    />
                    {formatEventType(eventType)}
                  </label>
                ))}
              </div>
            </div>

            <div>
              <Label className="block mb-1">Payload content</Label>
              <div className="space-y-2">
                <label className="flex items-start gap-2 text-sm text-muted-foreground">
                  <input
                    type="radio"
                    name="payloadMode"
                    className="mt-0.5 h-4 w-4 border-input text-blue-600 focus:ring-blue-500"
                    checked={form.payloadMode === 'metadata_only'}
                    onChange={() => setForm((prev) => ({ ...prev, payloadMode: 'metadata_only' }))}
                  />
                  <span>
                    <span className="block font-medium">Metadata only (recommended)</span>
                    <span className="block text-xs text-muted-foreground">
                      Sends meeting id, title, segment count, and timestamps. No transcript text.
                    </span>
                  </span>
                </label>
                <label className="flex items-start gap-2 text-sm text-muted-foreground">
                  <input
                    type="radio"
                    name="payloadMode"
                    className="mt-0.5 h-4 w-4 border-input text-blue-600 focus:ring-blue-500"
                    checked={form.payloadMode === 'full_content'}
                    onChange={() => setForm((prev) => ({ ...prev, payloadMode: 'full_content' }))}
                  />
                  <span>
                    <span className="block font-medium">Full content</span>
                    <span className="block text-xs text-amber-600">
                      Full content sends your meeting transcript text to this external URL over
                      the internet. Only enable this for endpoints you trust.
                    </span>
                  </span>
                </label>
              </div>
            </div>
          </div>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setFormOpen(false)}>
              Cancel
            </Button>
            <Button type="button" onClick={handleSave} disabled={saving}>
              {saving ? 'Saving...' : editingId ? 'Save changes' : 'Add webhook'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Delivery History Dialog */}
      {historyWebhook && (
        <WebhookDeliveryHistory webhook={historyWebhook} onClose={() => setHistoryWebhook(null)} />
      )}
    </div>
  );
}

function statusBadgeClass(status: WebhookDelivery['status']): string {
  switch (status) {
    case 'success':
      return 'bg-green-50 text-green-700';
    case 'failed':
      return 'bg-red-50 text-red-700';
    default:
      return 'bg-muted text-muted-foreground';
  }
}

interface WebhookDeliveryHistoryProps {
  webhook: Webhook;
  onClose: () => void;
}

function WebhookDeliveryHistory({ webhook, onClose }: WebhookDeliveryHistoryProps) {
  const [deliveries, setDeliveries] = useState<WebhookDelivery[]>([]);
  const [loading, setLoading] = useState(true);
  const [retryingId, setRetryingId] = useState<string | null>(null);

  const loadDeliveries = useCallback(async () => {
    try {
      const result = await webhookService.listDeliveries(webhook.id, 50, 0);
      setDeliveries(result.deliveries);
    } catch (err) {
      console.error('Error loading webhook deliveries:', err);
      toast.error('Failed to load delivery history');
    } finally {
      setLoading(false);
    }
  }, [webhook.id]);

  useEffect(() => {
    loadDeliveries();
  }, [loadDeliveries]);

  const handleRetry = async (delivery: WebhookDelivery) => {
    setRetryingId(delivery.id);
    try {
      await webhookService.retryDelivery(delivery.id);
      toast.success('Retry queued');
      await loadDeliveries();
    } catch (err) {
      console.error('Error retrying delivery:', err);
      toast.error('Failed to queue retry');
    } finally {
      setRetryingId(null);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>Delivery history — {webhook.url}</DialogTitle>
        </DialogHeader>

        <div className="max-h-[60vh] overflow-y-auto">
          {loading ? (
            <p className="text-sm text-muted-foreground">Loading...</p>
          ) : deliveries.length === 0 ? (
            <p className="text-sm text-muted-foreground">No deliveries yet.</p>
          ) : (
            <table className="w-full text-sm">
              <thead>
                <tr className="text-left text-xs text-muted-foreground border-b">
                  <th className="py-1.5 pr-2 font-medium">Event</th>
                  <th className="py-1.5 pr-2 font-medium">Status</th>
                  <th className="py-1.5 pr-2 font-medium">Attempts</th>
                  <th className="py-1.5 pr-2 font-medium">Response</th>
                  <th className="py-1.5 pr-2 font-medium">Updated</th>
                  <th className="py-1.5 font-medium" />
                </tr>
              </thead>
              <tbody className="divide-y">
                {deliveries.map((delivery) => (
                  <tr key={delivery.id}>
                    <td className="py-1.5 pr-2 whitespace-nowrap">{delivery.event_type}</td>
                    <td className="py-1.5 pr-2">
                      <span
                        className={`inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${statusBadgeClass(delivery.status)}`}
                        title={delivery.last_error ?? undefined}
                      >
                        {delivery.status}
                      </span>
                    </td>
                    <td className="py-1.5 pr-2">
                      {delivery.attempt_count}/{delivery.max_attempts}
                    </td>
                    <td className="py-1.5 pr-2">{delivery.response_status_code ?? '—'}</td>
                    <td className="py-1.5 pr-2 whitespace-nowrap text-muted-foreground">
                      {new Date(delivery.updated_at).toLocaleString(undefined, { hour12: false })}
                    </td>
                    <td className="py-1.5">
                      {delivery.status === 'failed' && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          disabled={retryingId === delivery.id}
                          onClick={() => handleRetry(delivery)}
                        >
                          Retry
                        </Button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>

        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Close
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
