import { useState, useEffect, useCallback } from 'react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import { Input } from './ui/input';
import { Label } from './ui/label';
import { Switch } from './ui/switch';
import { RefreshCw, Copy } from 'lucide-react';
import { localApiService, LocalApiStatus } from '@/services/localApiService';
import { cn } from '@/lib/utils';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { confirmAction } from '@/lib/confirmAction';

export function LocalApiSettings() {
  const isIOSPhone = useIsIOSPhone();
  const [status, setStatus] = useState<LocalApiStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [portDraft, setPortDraft] = useState('');
  const [savingPort, setSavingPort] = useState(false);
  const [toggling, setToggling] = useState(false);
  const [regenerating, setRegenerating] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      const data = await localApiService.getStatus();
      setStatus(data);
      setPortDraft(String(data.port));
    } catch (err) {
      console.error('Error loading local API status:', err);
      toast.error('Failed to load local API status');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const showNewKey = (key: string) => {
    toast.success('API key generated', {
      description: `${key} (copied to clipboard). It will not be shown again.`,
      duration: 15000,
    });
    navigator.clipboard.writeText(key).catch(() => {});
  };

  const handleToggle = async (enabled: boolean) => {
    setToggling(true);
    try {
      if (enabled) {
        const newKey = await localApiService.enable();
        if (newKey) showNewKey(newKey);
      } else {
        await localApiService.disable();
      }
      await loadStatus();
    } catch (err) {
      console.error('Error toggling local API:', err);
      toast.error(`Failed to ${enabled ? 'enable' : 'disable'} local API`);
    } finally {
      setToggling(false);
    }
  };

  const handleSavePort = async () => {
    const port = Number(portDraft);
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      toast.error('Port must be a number between 1024 and 65535');
      return;
    }

    setSavingPort(true);
    try {
      await localApiService.setPort(port);
      toast.success('Port updated');
      await loadStatus();
    } catch (err) {
      console.error('Error setting local API port:', err);
      toast.error(`Failed to update port: ${err}`);
    } finally {
      setSavingPort(false);
    }
  };

  const handleRegenerateKey = async () => {
    if (
      !(await confirmAction(
        'Regenerate the local API key? Any script or tool using the current key will need to be updated.',
        { okLabel: 'Regenerate' }
      ))
    )
      return;

    setRegenerating(true);
    try {
      const newKey = await localApiService.regenerateKey();
      showNewKey(newKey);
      await loadStatus();
    } catch (err) {
      console.error('Error regenerating local API key:', err);
      toast.error('Failed to regenerate API key');
    } finally {
      setRegenerating(false);
    }
  };

  const copyBaseUrl = async (port: number) => {
    const url = `http://127.0.0.1:${port}/api/v1`;
    try {
      await navigator.clipboard.writeText(url);
      toast.success('Base URL copied to clipboard');
    } catch {
      toast.error('Failed to copy base URL');
    }
  };

  if (loading || !status) {
    return <p className="text-sm text-muted-foreground">Loading local API settings...</p>;
  }

  return (
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between gap-4">
        <div>
          <p className="text-sm font-medium text-foreground">
            Local REST API{' '}
            <span
              className={`ml-1 inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${
                status.running ? 'bg-green-50 text-green-700' : 'bg-muted text-muted-foreground'
              }`}
            >
              {status.running ? 'Running' : 'Stopped'}
            </span>
          </p>
          <p className="text-xs text-muted-foreground mt-0.5">
            Lets local scripts and tools read your meetings, transcripts, and summaries over
            HTTP. Loopback-only — never reachable from other machines.
          </p>
        </div>
        <Switch checked={status.enabled} disabled={toggling} onCheckedChange={handleToggle} />
      </div>

      {status.enabled && (
        <div
          className={cn(
            'space-y-4 border-border',
            isIOSPhone ? 'rounded-2xl border bg-muted/40 p-4' : 'border rounded-md p-3'
          )}
        >
          <div>
            <Label htmlFor="local-api-port" className="block mb-1">
              Port
            </Label>
            <div className="flex items-center gap-2">
              <Input
                id="local-api-port"
                type="number"
                min={1024}
                max={65535}
                value={portDraft}
                onChange={(e) => setPortDraft(e.target.value)}
                className="max-w-[120px]"
              />
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={savingPort || portDraft === String(status.port)}
                onClick={handleSavePort}
              >
                {savingPort ? 'Saving...' : 'Save'}
              </Button>
            </div>
          </div>

          <div>
            <Label className="block mb-1">Base URL</Label>
            <div className="flex items-center gap-2">
              <code className="text-xs bg-muted rounded px-2 py-1 text-muted-foreground">
                http://127.0.0.1:{status.port}/api/v1
              </code>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                onClick={() => copyBaseUrl(status.port)}
              >
                <Copy className="h-4 w-4" />
              </Button>
            </div>
          </div>

          <div>
            <Label className="block mb-1">API key</Label>
            <p className="text-xs text-muted-foreground mb-2">
              {status.has_api_key
                ? `Active${status.key_created_at ? ` since ${new Date(status.key_created_at).toLocaleString(undefined, { hour12: false })}` : ''}. Send it as "Authorization: Bearer <key>".`
                : 'No API key yet.'}
            </p>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={regenerating}
              onClick={handleRegenerateKey}
            >
              <RefreshCw className="h-4 w-4" />
              {regenerating ? 'Regenerating...' : 'Regenerate key'}
            </Button>
          </div>

          <p className="text-xs text-muted-foreground">
            See <code>docs/local-api.md</code> in the Skjald repository for the full endpoint
            reference.
          </p>
        </div>
      )}
    </div>
  );
}
