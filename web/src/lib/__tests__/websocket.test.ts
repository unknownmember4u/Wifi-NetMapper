import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  buildWebSocketUrl,
  LiveEventsClient,
  type WebSocketConnectionStatus,
} from '../websocket';

class MockWebSocket {
  public onopen: ((ev: Event) => void) | null = null;
  public onmessage: ((ev: MessageEvent) => void) | null = null;
  public onerror: ((ev: Event) => void) | null = null;
  public onclose: ((ev: CloseEvent) => void) | null = null;
  public closedWith: { code?: number; reason?: string } | null = null;

  constructor(public readonly url: string) {}

  close(code?: number, reason?: string) {
    this.closedWith = { code, reason };
  }

  emitOpen() {
    this.onopen?.(new Event('open'));
  }

  emitMessage(data: string) {
    this.onmessage?.(new MessageEvent('message', { data }));
  }

  emitClose() {
    this.onclose?.(new CloseEvent('close'));
  }
}

describe('LiveEventsClient', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('derives ws:// and wss:// URLs cleanly', () => {
    expect(buildWebSocketUrl('http://127.0.0.1:8080')).toBe('ws://127.0.0.1:8080/ws');
    expect(buildWebSocketUrl('https://localhost:8443/')).toBe('wss://localhost:8443/ws');
  });

  it('ignores malformed messages, deduplicates listeners, and delivers valid typed events', () => {
    let socket!: MockWebSocket;
    const client = new LiveEventsClient({
      baseUrl: 'http://127.0.0.1:8080',
      webSocketFactory: (url) => {
        socket = new MockWebSocket(url);
        return socket as unknown as WebSocket;
      },
    });

    const received: unknown[] = [];
    const listener = (ev: unknown) => received.push(ev);
    const unsub1 = client.subscribeMessages(listener);
    const unsub2 = client.subscribeMessages(listener);

    client.connect();
    socket.emitOpen();
    expect(client.getStatus()).toBe('connected');

    // Malformed payloads must not throw or deliver events
    socket.emitMessage('{bad-json');
    socket.emitMessage(JSON.stringify({ unexpected: true }));
    expect(received).toHaveLength(0);

    // Valid event delivered once despite duplicate subscription
    socket.emitMessage(
      JSON.stringify({
        event_type: 'device_first_observed',
        device_id: 'mac:00:11:22:33:44:55',
        timestamp: 1700000000000,
        timestamp_utc: '2023-11-14 22:13:20 UTC',
        metadata: { vendor: 'Acme' },
      }),
    );
    expect(received).toHaveLength(1);

    unsub1();
    unsub2();
    client.disconnect();
    expect(socket.closedWith?.code).toBe(1000);
    expect(client.getStatus()).toBe('disconnected');
  });

  it('reconnects with exponential backoff and stops after maxReconnectAttempts', async () => {
    vi.useFakeTimers();
    const sockets: MockWebSocket[] = [];

    const client = new LiveEventsClient({
      baseUrl: 'http://127.0.0.1:8080',
      initialRetryDelayMs: 100,
      maxRetryDelayMs: 400,
      maxReconnectAttempts: 3,
      webSocketFactory: (url) => {
        const ws = new MockWebSocket(url);
        sockets.push(ws);
        return ws as unknown as WebSocket;
      },
    });

    const statuses: WebSocketConnectionStatus[] = [];
    client.subscribeStatus((status) => statuses.push(status));

    client.connect();
    expect(sockets).toHaveLength(1);
    expect(client.getStatus()).toBe('connecting');

    // Close 1 -> schedules retry 1 at 100ms
    sockets[0].emitClose();
    expect(client.getStatus()).toBe('reconnecting');
    await vi.advanceTimersByTimeAsync(100);
    expect(sockets).toHaveLength(2);

    // Close 2 -> schedules retry 2 at 200ms
    sockets[1].emitClose();
    await vi.advanceTimersByTimeAsync(200);
    expect(sockets).toHaveLength(3);

    // Close 3 -> schedules retry 3 at 400ms
    sockets[2].emitClose();
    await vi.advanceTimersByTimeAsync(400);
    expect(sockets).toHaveLength(4);

    // Close 4 -> exceeds maxReconnectAttempts (3), transitions to disconnected cleanly
    sockets[3].emitClose();
    expect(client.getStatus()).toBe('disconnected');

    await vi.advanceTimersByTimeAsync(2000);
    expect(sockets).toHaveLength(4);
    expect(statuses).toContain('reconnecting');
  });
});
