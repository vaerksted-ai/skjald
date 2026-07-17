/**
 * Webhook Service
 *
 * Handles all outbound-webhook-related Tauri backend calls.
 * Pure 1-to-1 wrapper - no error handling changes, exact same behavior as direct invoke calls.
 */

import { invoke } from '@tauri-apps/api/core';

export type WebhookPayloadMode = 'metadata_only' | 'full_content';

export interface Webhook {
  id: string;
  url: string;
  secret: string;
  description: string | null;
  event_types: string; // JSON-encoded string[]
  enabled: boolean;
  payload_mode: WebhookPayloadMode;
  created_at: string;
  updated_at: string;
}

export type WebhookDeliveryStatus = 'pending' | 'success' | 'failed';

export interface WebhookDelivery {
  id: string;
  webhook_id: string;
  event_type: string;
  payload: string;
  payload_mode: WebhookPayloadMode;
  status: WebhookDeliveryStatus;
  attempt_count: number;
  max_attempts: number;
  next_retry_at: string | null;
  last_error: string | null;
  response_status_code: number | null;
  response_body_snippet: string | null;
  created_at: string;
  updated_at: string;
  delivered_at: string | null;
}

export interface PaginatedDeliveries {
  deliveries: WebhookDelivery[];
  total: number;
}

/** Event types Skjald currently emits. Kept in sync with `webhooks/events.rs`. */
export const WEBHOOK_EVENT_TYPES = ['transcription.completed'] as const;

export class WebhookService {
  async listWebhooks(): Promise<Webhook[]> {
    return invoke<Webhook[]>('api_list_webhooks');
  }

  async createWebhook(
    url: string,
    description: string | null,
    eventTypes: string[],
    payloadMode: WebhookPayloadMode
  ): Promise<Webhook> {
    return invoke<Webhook>('api_create_webhook', {
      url,
      description,
      eventTypes,
      payloadMode,
    });
  }

  async updateWebhook(
    id: string,
    url: string,
    description: string | null,
    eventTypes: string[],
    payloadMode: WebhookPayloadMode
  ): Promise<boolean> {
    return invoke<boolean>('api_update_webhook', {
      id,
      url,
      description,
      eventTypes,
      payloadMode,
    });
  }

  async deleteWebhook(id: string): Promise<boolean> {
    return invoke<boolean>('api_delete_webhook', { id });
  }

  async toggleWebhook(id: string, enabled: boolean): Promise<boolean> {
    return invoke<boolean>('api_toggle_webhook', { id, enabled });
  }

  async regenerateSecret(id: string): Promise<string> {
    return invoke<string>('api_regenerate_webhook_secret', { id });
  }

  async sendTestPing(id: string): Promise<void> {
    return invoke<void>('api_send_test_webhook_ping', { id });
  }

  async listDeliveries(
    webhookId: string | null,
    limit: number,
    offset: number
  ): Promise<PaginatedDeliveries> {
    return invoke<PaginatedDeliveries>('api_list_webhook_deliveries', {
      webhookId,
      limit,
      offset,
    });
  }

  async retryDelivery(deliveryId: string): Promise<boolean> {
    return invoke<boolean>('api_retry_webhook_delivery', { deliveryId });
  }
}

// Export singleton instance
export const webhookService = new WebhookService();
