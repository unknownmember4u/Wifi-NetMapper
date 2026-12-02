import { normalizeApiBaseUrl } from './api-client';
import type { WsEventMessage } from '../types/api';

export type WebSocketConnectionStatus =
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'disconnected';

export type WsMessageListener = (event: WsEventMessage) => void;
export type WsStatusListener = (status: WebSocketConnectionStatus, attempt: number) => void;

export interface LiveEventsClientOptions {
  baseUrl: string;
  initialRetryDelayMs?: number;
  maxRetryDelayMs?: number;
  maxReconnectAttempts?: number;
  webSocketFactory?: (url: string) => WebSocket;
}

export function buildWebSocketUrl(apiBaseUrl: string): string {
  const normalized = normalizeApiBaseUrl(apiBaseUrl);
  const parsed = new URL(normalized);
  parsed.protocol = parsed.protocol === 'https:' ? 'wss:' : 'ws:';
  parsed.pathname = `${parsed.pathname.replace(/\/+$/, '')}/ws`;
  parsed.search = '';
  parsed.hash = '';
  return parsed.toString();
}

function isValidWsEventMessage(value: unknown): value is WsEventMessage {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const obj = value as Record<string, unknown>;
  return (
    typeof obj.event_type === 'string' &&
    (obj.device_id === null || typeof obj.device_id === 'string') &&
    typeof obj.timestamp === 'number' &&
    typeof obj.timestamp_utc === 'string' &&
    typeof obj.metadata === 'object' &&
    obj.metadata !== null
  );
}

export class LiveEventsClient {
  private readonly wsUrl: string;
  private readonly initialRetryDelayMs: number;
  private readonly maxRetryDelayMs: number;
  private readonly maxReconnectAttempts: number;
  private readonly webSocketFactory: (url: string) => WebSocket;

  private socket: WebSocket | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private status: WebSocketConnectionStatus = 'disconnected';
  private reconnectAttempts = 0;
  private stopped = false;

  private readonly messageListeners = new Set<WsMessageListener>();
  private readonly statusListeners = new Set<WsStatusListener>();

  constructor(options: LiveEventsClientOptions) {
    this.wsUrl = buildWebSocketUrl(options.baseUrl);
    this.initialRetryDelayMs = options.initialRetryDelayMs ?? 1_000;
    this.maxRetryDelayMs = options.maxRetryDelayMs ?? 30_000;
    this.maxReconnectAttempts = options.maxReconnectAttempts ?? 8;
    this.webSocketFactory = options.webSocketFactory ?? ((url) => new WebSocket(url));
  }

  public getStatus(): WebSocketConnectionStatus {
    return this.status;
  }

  public getUrl(): string {
    return this.wsUrl;
  }

  public subscribeMessages(listener: WsMessageListener): () => void {
    this.messageListeners.add(listener);
    return () => {
      this.messageListeners.delete(listener);
    };
  }

  public subscribeStatus(listener: WsStatusListener): () => void {
    this.statusListeners.add(listener);
    listener(this.status, this.reconnectAttempts);
    return () => {
      this.statusListeners.delete(listener);
    };
  }

  public connect(): void {
    if (this.socket && (this.status === 'connecting' || this.status === 'connected')) {
      return;
    }
    this.stopped = false;
    this.clearReconnectTimer();
    this.openSocket(false);
  }

  public reconnectNow(): void {
    this.stopped = false;
    this.reconnectAttempts = 0;
    this.clearReconnectTimer();
    this.closeSocketOnly();
    this.openSocket(false);
  }

  public disconnect(): void {
    this.stopped = true;
    this.reconnectAttempts = 0;
    this.clearReconnectTimer();
    this.closeSocketOnly();
    this.setStatus('disconnected');
  }

  private openSocket(isRetry: boolean): void {
    if (this.stopped) {
      return;
    }
    this.setStatus(isRetry ? 'reconnecting' : 'connecting');

    let ws: WebSocket;
    try {
      ws = this.webSocketFactory(this.wsUrl);
    } catch {
      this.scheduleReconnect();
      return;
    }

    this.socket = ws;

    ws.onopen = () => {
      if (this.stopped || this.socket !== ws) {
        return;
      }
      this.reconnectAttempts = 0;
      this.setStatus('connected');
    };

    ws.onmessage = (msgEvent) => {
      if (this.stopped || this.socket !== ws || typeof msgEvent.data !== 'string') {
        return;
      }
      try {
        const parsed: unknown = JSON.parse(msgEvent.data);
        if (isValidWsEventMessage(parsed)) {
          for (const listener of this.messageListeners) {
            listener(parsed);
          }
        }
      } catch {
        // Ignore malformed JSON payloads safely without crashing the stream.
      }
    };

    ws.onerror = () => {
      // Let onclose handle reconnection scheduling cleanly.
    };

    ws.onclose = () => {
      if (this.socket !== ws) {
        return;
      }
      this.socket = null;
      if (this.stopped) {
        this.setStatus('disconnected');
        return;
      }
      this.scheduleReconnect();
    };
  }

  private scheduleReconnect(): void {
    if (this.stopped) {
      this.setStatus('disconnected');
      return;
    }
    if (this.reconnectAttempts >= this.maxReconnectAttempts) {
      this.setStatus('disconnected');
      return;
    }

    const delay = Math.min(
      this.initialRetryDelayMs * Math.pow(2, this.reconnectAttempts),
      this.maxRetryDelayMs,
    );
    this.reconnectAttempts += 1;
    this.setStatus('reconnecting');

    this.clearReconnectTimer();
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.openSocket(true);
    }, delay);
  }

  private closeSocketOnly(): void {
    if (this.socket) {
      const s = this.socket;
      this.socket = null;
      s.onopen = null;
      s.onmessage = null;
      s.onerror = null;
      s.onclose = null;
      try {
        s.close(1000, 'Client closed connection');
      } catch {
        // Ignore close errors if socket is not yet open.
      }
    }
  }

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private setStatus(next: WebSocketConnectionStatus): void {
    this.status = next;
    for (const listener of this.statusListeners) {
      listener(next, this.reconnectAttempts);
    }
  }
}
