import type {
  ApiErrorResponse,
  DeviceEventsResponse,
  DeviceResponse,
  DevicesListResponse,
  DevicesQueryParams,
  EventsListResponse,
  EventsQueryParams,
  HealthResponse,
  NetworkResponse,
  ScanResponse,
  TopologyResponse,
} from '../types/api';

export const DEFAULT_API_BASE_URL = 'http://127.0.0.1:8080';
const STORAGE_KEY = 'wifi_netmapper_api_base_url';
const DEVICE_ID_REGEX = /^[A-Za-z0-9:._-]{1,128}$/;

export class ApiClientError extends Error {
  public readonly status: number;
  public readonly code: string;
  public readonly isNetworkError: boolean;
  public readonly isTimeout: boolean;

  constructor(
    message: string,
    options: {
      status?: number;
      code?: string;
      isNetworkError?: boolean;
      isTimeout?: boolean;
    } = {},
  ) {
    super(message);
    this.name = 'ApiClientError';
    this.status = options.status ?? 0;
    this.code = options.code ?? 'unknown_error';
    this.isNetworkError = options.isNetworkError ?? false;
    this.isTimeout = options.isTimeout ?? false;
  }
}

export function normalizeApiBaseUrl(rawUrl: string): string {
  const trimmed = rawUrl.trim().replace(/\/+$/, '');
  if (!trimmed) {
    throw new ApiClientError('API base URL cannot be empty.', {
      code: 'invalid_base_url',
    });
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new ApiClientError('Invalid API base URL format.', {
      code: 'invalid_base_url',
    });
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new ApiClientError('API base URL must use http:// or https://.', {
      code: 'invalid_base_url',
    });
  }
  return parsed.origin + parsed.pathname.replace(/\/+$/, '');
}

export function getInitialApiBaseUrl(): string {
  const envUrl = import.meta.env.VITE_API_BASE_URL as string | undefined;
  try {
    const stored = typeof window !== 'undefined' ? window.localStorage.getItem(STORAGE_KEY) : null;
    if (stored) {
      return normalizeApiBaseUrl(stored);
    }
  } catch {
    // Ignore storage read errors in restricted contexts.
  }
  if (envUrl && envUrl.trim()) {
    try {
      return normalizeApiBaseUrl(envUrl);
    } catch {
      return DEFAULT_API_BASE_URL;
    }
  }
  return DEFAULT_API_BASE_URL;
}

export function persistApiBaseUrl(url: string): string {
  const normalized = normalizeApiBaseUrl(url);
  try {
    if (typeof window !== 'undefined') {
      window.localStorage.setItem(STORAGE_KEY, normalized);
    }
  } catch {
    // Ignore storage write errors.
  }
  return normalized;
}

export function validateDeviceId(id: string): string {
  if (!DEVICE_ID_REGEX.test(id)) {
    throw new ApiClientError(
      'Invalid device ID format. Expected 1-128 characters using letters, digits, :, ., _, or -.',
      { status: 400, code: 'invalid_device_id' },
    );
  }
  return id;
}

export interface ApiRequestOptions {
  baseUrl?: string;
  timeoutMs?: number;
  signal?: AbortSignal;
}

async function requestJson<T>(
  path: string,
  init: RequestInit = {},
  options: ApiRequestOptions = {},
): Promise<T> {
  const baseUrl = normalizeApiBaseUrl(options.baseUrl ?? getInitialApiBaseUrl());
  const timeoutMs = options.timeoutMs ?? 10_000;
  const controller = new AbortController();
  let timedOut = false;

  const onExternalAbort = () => controller.abort();
  if (options.signal) {
    if (options.signal.aborted) {
      controller.abort();
    } else {
      options.signal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }

  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);

  try {
    const response = await fetch(`${baseUrl}${path}`, {
      ...init,
      signal: controller.signal,
      headers: {
        Accept: 'application/json',
        ...init.headers,
      },
    });

    if (!response.ok) {
      let code = `http_${response.status}`;
      let message = `Request failed with status ${response.status}`;
      try {
        const errBody = (await response.json()) as Partial<ApiErrorResponse>;
        if (errBody.error?.code) {
          code = errBody.error.code;
        }
        if (errBody.error?.message) {
          message = errBody.error.message;
        }
      } catch {
        // Fallback to status-based error message if response body is not JSON.
      }
      throw new ApiClientError(message, { status: response.status, code });
    }

    try {
      return (await response.json()) as T;
    } catch {
      throw new ApiClientError('Received malformed JSON response from API.', {
        status: response.status,
        code: 'invalid_json',
      });
    }
  } catch (err) {
    if (err instanceof ApiClientError) {
      throw err;
    }
    if (timedOut) {
      throw new ApiClientError(`API request timed out after ${timeoutMs}ms.`, {
        code: 'timeout',
        isTimeout: true,
      });
    }
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw new ApiClientError('API request was cancelled.', {
        code: 'aborted',
      });
    }
    throw new ApiClientError('Backend API is unreachable. Ensure wifi-map serve is running.', {
      code: 'network_error',
      isNetworkError: true,
    });
  } finally {
    clearTimeout(timer);
    if (options.signal) {
      options.signal.removeEventListener('abort', onExternalAbort);
    }
  }
}

function buildQuery(entries: Record<string, string | number | boolean | undefined>): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(entries)) {
    if (value !== undefined && value !== '') {
      params.set(key, String(value));
    }
  }
  const encoded = params.toString();
  return encoded ? `?${encoded}` : '';
}

export function fetchHealth(options?: ApiRequestOptions): Promise<HealthResponse> {
  return requestJson<HealthResponse>('/api/health', { method: 'GET' }, options);
}

export function fetchNetwork(options?: ApiRequestOptions): Promise<NetworkResponse> {
  return requestJson<NetworkResponse>('/api/network', { method: 'GET' }, options);
}

export function fetchDevices(
  params: DevicesQueryParams = {},
  options?: ApiRequestOptions,
): Promise<DevicesListResponse> {
  const query = buildQuery({
    limit: params.limit,
    offset: params.offset,
    status: params.status,
    search: params.search?.trim() || undefined,
  });
  return requestJson<DevicesListResponse>(`/api/devices${query}`, { method: 'GET' }, options);
}

export function fetchDevice(
  deviceId: string,
  options?: ApiRequestOptions,
): Promise<DeviceResponse> {
  const validId = validateDeviceId(deviceId);
  return requestJson<DeviceResponse>(
    `/api/devices/${encodeURIComponent(validId)}`,
    { method: 'GET' },
    options,
  );
}

export function fetchDeviceEvents(
  deviceId: string,
  params: Omit<EventsQueryParams, 'device_id'> = {},
  options?: ApiRequestOptions,
): Promise<DeviceEventsResponse> {
  const validId = validateDeviceId(deviceId);
  const query = buildQuery({
    limit: params.limit,
    offset: params.offset,
    changes_only: params.changes_only,
  });
  return requestJson<DeviceEventsResponse>(
    `/api/devices/${encodeURIComponent(validId)}/events${query}`,
    { method: 'GET' },
    options,
  );
}

export function fetchEvents(
  params: EventsQueryParams = {},
  options?: ApiRequestOptions,
): Promise<EventsListResponse> {
  if (params.device_id !== undefined) {
    validateDeviceId(params.device_id);
  }
  const query = buildQuery({
    limit: params.limit,
    offset: params.offset,
    changes_only: params.changes_only,
    device_id: params.device_id,
  });
  return requestJson<EventsListResponse>(`/api/events${query}`, { method: 'GET' }, options);
}

export function fetchTopology(options?: ApiRequestOptions): Promise<TopologyResponse> {
  return requestJson<TopologyResponse>('/api/topology', { method: 'GET' }, options);
}

export function triggerScan(options?: ApiRequestOptions): Promise<ScanResponse> {
  return requestJson<ScanResponse>(
    '/api/scan',
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{}',
    },
    { timeoutMs: 20_000, ...options },
  );
}
