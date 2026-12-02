import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  ApiClientError,
  DEFAULT_API_BASE_URL,
  fetchDevice,
  fetchDevices,
  fetchHealth,
  fetchNetwork,
  normalizeApiBaseUrl,
  triggerScan,
  validateDeviceId,
} from '../api-client';

describe('api-client', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('uses loopback 127.0.0.1:8080 as default and validates base URLs', () => {
    expect(DEFAULT_API_BASE_URL).toBe('http://127.0.0.1:8080');
    expect(normalizeApiBaseUrl('http://127.0.0.1:8080/')).toBe('http://127.0.0.1:8080');
    expect(() => normalizeApiBaseUrl('')).toThrow(ApiClientError);
    expect(() => normalizeApiBaseUrl('ftp://127.0.0.1:8080')).toThrow(ApiClientError);
    expect(() => normalizeApiBaseUrl('not-a-url')).toThrow(ApiClientError);
  });

  it('validates device IDs and encodes them in URLs', async () => {
    expect(() => validateDeviceId('')).toThrow(ApiClientError);
    expect(() => validateDeviceId('bad$id')).toThrow(ApiClientError);
    expect(validateDeviceId('mac:aa:bb:cc:dd:ee:ff')).toBe('mac:aa:bb:cc:dd:ee:ff');

    const fetchMock = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          id: 'mac:aa:bb:cc:dd:ee:ff',
          vendor: 'Acme',
          hostnames: [],
          status: 'online',
          first_seen_ms: 1,
          last_seen_ms: 2,
          first_seen_utc: '2026-01-01 00:00:00 UTC',
          last_seen_utc: '2026-01-01 00:00:01 UTC',
          addresses: [],
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);

    await fetchDevice('mac:aa:bb:cc:dd:ee:ff', { baseUrl: 'http://127.0.0.1:8080' });
    expect(fetchMock).toHaveBeenCalledWith(
      'http://127.0.0.1:8080/api/devices/mac%3Aaa%3Abb%3Acc%3Add%3Aee%3Aff',
      expect.objectContaining({ method: 'GET' }),
    );
  });

  it('serializes pagination, status, and search query params for devices', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          devices: [],
          pagination: { limit: 20, offset: 40, total: 0 },
        }),
        { status: 200 },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);

    await fetchDevices(
      { limit: 20, offset: 40, status: 'offline', search: 'synology' },
      { baseUrl: 'http://127.0.0.1:8080' },
    );

    expect(fetchMock).toHaveBeenCalledWith(
      'http://127.0.0.1:8080/api/devices?limit=20&offset=40&status=offline&search=synology',
      expect.anything(),
    );
  });

  it('parses structured backend API errors (e.g. 503 network_unavailable, 409 scan_in_progress)', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: {
              code: 'network_unavailable',
              message: 'Active network context is unavailable',
            },
          }),
          { status: 503 },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: {
              code: 'scan_in_progress',
              message: 'A network scan is already in progress',
            },
          }),
          { status: 409 },
        ),
      );
    vi.stubGlobal('fetch', fetchMock);

    await expect(fetchNetwork({ baseUrl: 'http://127.0.0.1:8080' })).rejects.toMatchObject({
      status: 503,
      code: 'network_unavailable',
      message: 'Active network context is unavailable',
    });

    await expect(triggerScan({ baseUrl: 'http://127.0.0.1:8080' })).rejects.toMatchObject({
      status: 409,
      code: 'scan_in_progress',
    });
  });

  it('handles unreachable backend, malformed JSON, and request timeouts cleanly', async () => {
    const fetchMock = vi
      .fn()
      .mockRejectedValueOnce(new TypeError('Failed to fetch'))
      .mockResolvedValueOnce(new Response('not-json', { status: 200 }));
    vi.stubGlobal('fetch', fetchMock);

    await expect(fetchHealth({ baseUrl: 'http://127.0.0.1:8080' })).rejects.toMatchObject({
      isNetworkError: true,
      code: 'network_error',
    });

    await expect(fetchHealth({ baseUrl: 'http://127.0.0.1:8080' })).rejects.toMatchObject({
      code: 'invalid_json',
    });

    vi.useFakeTimers();
    vi.stubGlobal(
      'fetch',
      vi.fn(
        (_url: string, init?: RequestInit) =>
          new Promise<Response>((_resolve, reject) => {
            init?.signal?.addEventListener('abort', () => {
              reject(new DOMException('Aborted', 'AbortError'));
            });
          }),
      ),
    );

    const promise = fetchHealth({ baseUrl: 'http://127.0.0.1:8080', timeoutMs: 250 });
    const assertion = expect(promise).rejects.toMatchObject({
      isTimeout: true,
      code: 'timeout',
    });
    await vi.advanceTimersByTimeAsync(250);
    await assertion;
  });
});
