import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import {
  DEFAULT_API_BASE_URL,
  getInitialApiBaseUrl,
  persistApiBaseUrl,
} from '../lib/api-client';
import { createAppQueryClient } from '../lib/query-client';
import { LiveEventsClient, type WebSocketConnectionStatus } from '../lib/websocket';
import type { WsEventMessage } from '../types/api';

interface ApiSettingsContextValue {
  apiBaseUrl: string;
  setApiBaseUrl: (nextUrl: string) => void;
  resetApiBaseUrl: () => void;
}

const ApiSettingsContext = createContext<ApiSettingsContextValue | null>(null);

interface LiveEventsContextValue {
  status: WebSocketConnectionStatus;
  reconnectAttempts: number;
  liveEvents: WsEventMessage[];
  reconnect: () => void;
  clearLiveEvents: () => void;
}

const LiveEventsContext = createContext<LiveEventsContextValue | null>(null);

const MAX_LIVE_EVENTS = 50;

export function AppProviders({ children }: { children: React.ReactNode }) {
  const [queryClient] = useState(() => createAppQueryClient());
  const [apiBaseUrl, setApiBaseUrlState] = useState<string>(() => getInitialApiBaseUrl());

  const [wsStatus, setWsStatus] = useState<WebSocketConnectionStatus>('disconnected');
  const [reconnectAttempts, setReconnectAttempts] = useState(0);
  const [liveEvents, setLiveEvents] = useState<WsEventMessage[]>([]);

  const setApiBaseUrl = useCallback((nextUrl: string) => {
    const normalized = persistApiBaseUrl(nextUrl);
    setApiBaseUrlState(normalized);
    setLiveEvents([]);
  }, []);

  const resetApiBaseUrl = useCallback(() => {
    const normalized = persistApiBaseUrl(DEFAULT_API_BASE_URL);
    setApiBaseUrlState(normalized);
    setLiveEvents([]);
  }, []);

  const wsClient = useMemo(() => new LiveEventsClient({ baseUrl: apiBaseUrl }), [apiBaseUrl]);

  useEffect(() => {
    const unsubStatus = wsClient.subscribeStatus((status, attempt) => {
      setWsStatus(status);
      setReconnectAttempts(attempt);
    });

    const unsubMessages = wsClient.subscribeMessages((event) => {
      setLiveEvents((prev) => [event, ...prev].slice(0, MAX_LIVE_EVENTS));
      void queryClient.invalidateQueries({ queryKey: ['devices'] });
      void queryClient.invalidateQueries({ queryKey: ['events'] });
      void queryClient.invalidateQueries({ queryKey: ['topology'] });
    });

    wsClient.connect();

    return () => {
      unsubMessages();
      unsubStatus();
      wsClient.disconnect();
    };
  }, [wsClient, queryClient]);

  const reconnect = useCallback(() => {
    wsClient.reconnectNow();
  }, [wsClient]);

  const clearLiveEvents = useCallback(() => {
    setLiveEvents([]);
  }, []);

  const settingsValue = useMemo(
    () => ({ apiBaseUrl, setApiBaseUrl, resetApiBaseUrl }),
    [apiBaseUrl, setApiBaseUrl, resetApiBaseUrl],
  );

  const liveValue = useMemo(
    () => ({
      status: wsStatus,
      reconnectAttempts,
      liveEvents,
      reconnect,
      clearLiveEvents,
    }),
    [wsStatus, reconnectAttempts, liveEvents, reconnect, clearLiveEvents],
  );

  return (
    <QueryClientProvider client={queryClient}>
      <ApiSettingsContext.Provider value={settingsValue}>
        <LiveEventsContext.Provider value={liveValue}>{children}</LiveEventsContext.Provider>
      </ApiSettingsContext.Provider>
    </QueryClientProvider>
  );
}

export function useApiSettings(): ApiSettingsContextValue {
  const ctx = useContext(ApiSettingsContext);
  if (!ctx) {
    throw new Error('useApiSettings must be used inside AppProviders');
  }
  return ctx;
}

export function useLiveEvents(): LiveEventsContextValue {
  const ctx = useContext(LiveEventsContext);
  if (!ctx) {
    throw new Error('useLiveEvents must be used inside AppProviders');
  }
  return ctx;
}
