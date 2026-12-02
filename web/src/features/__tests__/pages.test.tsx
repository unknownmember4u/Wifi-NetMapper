import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../app/router';
import { AppProviders } from '../../app/providers';

function installMockWebSocket() {
  class StubWebSocket {
    onopen: ((ev: Event) => void) | null = null;
    onmessage: ((ev: MessageEvent) => void) | null = null;
    onerror: ((ev: Event) => void) | null = null;
    onclose: ((ev: CloseEvent) => void) | null = null;
    constructor() {
      setTimeout(() => this.onopen?.(new Event('open')), 0);
    }
    close() {}
  }
  vi.stubGlobal('WebSocket', StubWebSocket);
}

function renderWithRoute(initialEntry: string) {
  return render(
    <AppProviders>
      <MemoryRouter initialEntries={[initialEntry]}>
        <AppRoutes />
      </MemoryRouter>
    </AppProviders>,
  );
}

describe('Phase 10.1 UI pages and responsive shell', () => {
  beforeEach(() => {
    installMockWebSocket();
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows dashboard loading then disconnected state when backend is unreachable', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Connection refused')));
    renderWithRoute('/');

    expect(screen.getByText(/Connecting to WiFi-NetMapper daemon/i)).toBeInTheDocument();

    await waitFor(
      () => {
        expect(screen.getByText(/Backend Disconnected/i)).toBeInTheDocument();
      },
      { timeout: 3000 },
    );
  });

  it('renders real dashboard metrics, network info, and latest events', async () => {
    const fetchMock = vi.fn((input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/api/health')) {
        return Promise.resolve(
          new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
            status: 200,
          }),
        );
      }
      if (url.endsWith('/api/network')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              interface: {
                name: 'wlan0',
                index: 3,
                mac: '90:0F:0C:1C:D0:7B',
                state: 'up',
                ipv4: ['10.0.0.18/24'],
                ipv6: [],
              },
              address: '10.0.0.18/24',
              subnet: '10.0.0.0/24',
              gateway: '10.0.0.1',
            }),
            { status: 200 },
          ),
        );
      }
      if (url.includes('/api/devices')) {
        const total = url.includes('status=online')
          ? 27
          : url.includes('status=offline')
            ? 11
            : url.includes('status=unknown')
              ? 4
              : 42;
        return Promise.resolve(
          new Response(
            JSON.stringify({
              devices: [
                {
                  id: 'mac:00:00:00:00:00:01',
                  vendor: null,
                  hostnames: [],
                  status: 'online',
                  first_seen_ms: 1,
                  last_seen_ms: 2,
                  first_seen_utc: '2023-11-14 22:13:20 UTC',
                  last_seen_utc: '2023-11-14 22:13:25 UTC',
                  addresses: [],
                },
              ],
              pagination: { limit: 1, offset: 0, total },
            }),
            { status: 200 },
          ),
        );
      }
      if (url.includes('/api/events')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              events: [
                {
                  id: 1,
                  device_id: 'mac:00:11:22:33:44:55',
                  event_type: 'device_first_observed',
                  timestamp_ms: 1700000000000,
                  timestamp_utc: '2023-11-14 22:13:20 UTC',
                  metadata: { vendor: 'Acme' },
                },
              ],
              limit: 8,
              offset: 0,
              returned: 1,
            }),
            { status: 200 },
          ),
        );
      }
      return Promise.resolve(new Response('{}', { status: 404 }));
    });
    vi.stubGlobal('fetch', fetchMock);

    renderWithRoute('/');

    await waitFor(() => {
      expect(screen.getByText('Total Persisted Devices')).toBeInTheDocument();
      expect(screen.getByText('42')).toBeInTheDocument();
      expect(screen.getByText('27')).toBeInTheDocument();
      expect(screen.getByText('11')).toBeInTheDocument();
      expect(screen.getByText('4')).toBeInTheDocument();
      expect(screen.getByText('10.0.0.0/24')).toBeInTheDocument();
      expect(screen.getByText('device_first_observed')).toBeInTheDocument();
    });
  });

  it('supports device filtering, search, pagination, and never auto-scans on /devices', async () => {
    const user = userEvent.setup();
    const requestedUrls: string[] = [];

    const fetchMock = vi.fn((input: RequestInfo | URL) => {
      const url = String(input);
      requestedUrls.push(url);
      if (url.endsWith('/api/health')) {
        return Promise.resolve(
          new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
            status: 200,
          }),
        );
      }
      if (url.endsWith('/api/network')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              error: { code: 'network_unavailable', message: 'Unavailable' },
            }),
            { status: 503 },
          ),
        );
      }
      if (url.includes('/api/devices')) {
        const isOffline = url.includes('status=offline');
        const isSecondPage = url.includes('offset=20');
        return Promise.resolve(
          new Response(
            JSON.stringify({
              devices: [
                {
                  id: isOffline
                    ? 'mac:de:ad:be:ef:00:01'
                    : isSecondPage
                      ? 'mac:00:11:22:33:44:21'
                      : 'mac:00:11:22:33:44:01',
                  vendor: isOffline ? 'Raspberry Pi' : 'Synology',
                  hostnames: isOffline ? ['sensor.local'] : ['nas.local'],
                  status: isOffline ? 'offline' : 'online',
                  first_seen_ms: 1,
                  last_seen_ms: 2,
                  first_seen_utc: '2023-11-14 22:13:20 UTC',
                  last_seen_utc: '2023-11-14 22:13:25 UTC',
                  addresses: [
                    {
                      ip: isOffline ? '10.0.0.88' : '10.0.0.10',
                      mac: isOffline ? 'de:ad:be:ef:00:01' : '00:11:22:33:44:01',
                      interface: 'wlan0',
                      first_seen_ms: 1,
                      last_seen_ms: 2,
                      first_seen_utc: '2023-11-14 22:13:20 UTC',
                      last_seen_utc: '2023-11-14 22:13:25 UTC',
                    },
                  ],
                },
              ],
              pagination: { limit: 20, offset: isSecondPage ? 20 : 0, total: isOffline ? 1 : 25 },
            }),
            { status: 200 },
          ),
        );
      }
      return Promise.resolve(new Response('{}', { status: 404 }));
    });
    vi.stubGlobal('fetch', fetchMock);

    renderWithRoute('/devices');

    await waitFor(() => {
      expect(screen.getByText('mac:00:11:22:33:44:01')).toBeInTheDocument();
      expect(screen.getByText('Synology')).toBeInTheDocument();
    });

    // Must never trigger a scan automatically on page open
    expect(requestedUrls.some((u) => u.includes('/api/scan'))).toBe(false);

    // Pagination Next -> offset=20
    await user.click(screen.getByRole('button', { name: /Next/i }));
    await waitFor(() => {
      expect(screen.getByText('mac:00:11:22:33:44:21')).toBeInTheDocument();
    });

    // Filter Offline tab + search
    await user.click(screen.getByRole('tab', { name: 'Offline' }));
    await waitFor(() => {
      expect(screen.getByText('mac:de:ad:be:ef:00:01')).toBeInTheDocument();
    });

    await user.type(screen.getByLabelText('Search devices'), 'raspberry');
    await user.click(screen.getByRole('button', { name: 'Search' }));
    await waitFor(() => {
      expect(
        requestedUrls.some((u) => u.includes('status=offline') && u.includes('search=raspberry')),
      ).toBe(true);
    });

    // Responsive navigation toggle controls present
    expect(screen.getByLabelText('Open navigation menu')).toBeInTheDocument();
    expect(screen.getByLabelText('Close navigation menu')).toBeInTheDocument();
  });

  it('handles unavailable network context cleanly on /network', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/api/health')) {
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
              status: 200,
            }),
          );
        }
        return Promise.resolve(
          new Response(
            JSON.stringify({
              error: {
                code: 'network_unavailable',
                message: 'Active network context is unavailable',
              },
            }),
            { status: 503 },
          ),
        );
      }),
    );

    renderWithRoute('/network');

    await waitFor(() => {
      expect(screen.getByText('No Active Network Context')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /Retry Detection/i })).toBeInTheDocument();
    });
  });

  it('surfaces device count API error instead of silent zeroes and refreshes on Scan Network and WebSocket events', async () => {
    let deviceCount = 1;
    let scanCalls = 0;
    let failDevicesOnce = true;
    const socketRef: { current: CapturingWebSocket | null } = { current: null };

    class CapturingWebSocket {
      onopen: ((ev: Event) => void) | null = null;
      onmessage: ((ev: MessageEvent) => void) | null = null;
      onerror: ((ev: Event) => void) | null = null;
      onclose: ((ev: CloseEvent) => void) | null = null;
      constructor() {
        socketRef.current = this;
        setTimeout(() => this.onopen?.(new Event('open')), 0);
      }
      close() {}
    }
    vi.stubGlobal('WebSocket', CapturingWebSocket);

    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith('/api/scan') && method === 'POST') {
          scanCalls += 1;
          deviceCount = 2;
          return Promise.resolve(
            new Response(
              JSON.stringify({
                status: 'completed',
                devices_discovered: 2,
                persisted: 2,
                failed_persists: 0,
                degraded: false,
                failed_methods: [],
                duration_ms: 25,
                timestamp_ms: 1700000005000,
                timestamp_utc: '2023-11-14 22:13:25 UTC',
              }),
              { status: 200 },
            ),
          );
        }
        if (url.endsWith('/api/health')) {
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
              status: 200,
            }),
          );
        }
        if (url.endsWith('/api/network')) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                interface: {
                  name: 'wlan0',
                  index: 2,
                  mac: '00:11:22:33:44:55',
                  state: 'up',
                  ipv4: ['192.168.1.50/24'],
                  ipv6: [],
                },
                address: '192.168.1.50/24',
                subnet: '192.168.1.0/24',
                gateway: '192.168.1.1',
              }),
              { status: 200 },
            ),
          );
        }
        if (url.includes('/api/devices')) {
          if (failDevicesOnce) {
            return Promise.resolve(
              new Response(
                JSON.stringify({
                  error: { code: 'internal_error', message: 'Database temporarily locked' },
                }),
                { status: 500 },
              ),
            );
          }
          const parsed = new URL(url);
          const status = parsed.searchParams.get('status');
          const total = status === 'offline' || status === 'unknown' ? 0 : deviceCount;
          return Promise.resolve(
            new Response(
              JSON.stringify({
                devices: [],
                pagination: { limit: 1, offset: 0, total },
              }),
              { status: 200 },
            ),
          );
        }
        if (url.includes('/api/events')) {
          return Promise.resolve(
            new Response(JSON.stringify({ events: [], limit: 8, offset: 0, returned: 0 }), {
              status: 200,
            }),
          );
        }
        return Promise.resolve(new Response('{}', { status: 404 }));
      }),
    );

    const user = userEvent.setup();
    renderWithRoute('/');

    await waitFor(
      () => {
        expect(screen.getByText('Unable to load device counts')).toBeInTheDocument();
        expect(screen.getByText('Database temporarily locked')).toBeInTheDocument();
      },
      { timeout: 3000 },
    );
    expect(scanCalls).toBe(0);

    // Recover /api/devices and click manual Scan Network -> triggers POST /api/scan & invalidates queries
    failDevicesOnce = false;
    await user.click(screen.getByRole('button', { name: /Scan Network/i }));

    await waitFor(() => {
      expect(scanCalls).toBe(1);
      expect(screen.queryByText('Unable to load device counts')).not.toBeInTheDocument();
      expect(screen.getAllByText('2')).toHaveLength(2);
    });

    // Simulate incoming live WebSocket monitoring event -> invalidates ['devices'] & refreshes total
    deviceCount = 3;
    expect(socketRef.current).not.toBeNull();
    act(() => {
      socketRef.current?.onmessage?.(
        new MessageEvent('message', {
          data: JSON.stringify({
            event_type: 'device_first_observed',
            device_id: 'mac:aa:bb:cc:dd:ee:01',
            timestamp: 1700000010000,
            timestamp_utc: '2023-11-14 22:13:30 UTC',
            metadata: {},
          }),
        }),
      );
    });

    await waitFor(() => {
      expect(screen.getAllByText('3')).toHaveLength(2);
    });
  });
});
