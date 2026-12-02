import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  fetchDevice,
  fetchDeviceEvents,
  fetchDevices,
  fetchEvents,
  fetchHealth,
  fetchNetwork,
  fetchTopology,
  triggerScan,
} from '../lib/api-client';
import type { DevicesQueryParams, EventsQueryParams } from '../types/api';

export function useHealthQuery(baseUrl: string) {
  return useQuery({
    queryKey: ['health', baseUrl],
    queryFn: ({ signal }) => fetchHealth({ baseUrl, signal }),
    refetchInterval: 15_000,
  });
}

export function useNetworkQuery(baseUrl: string) {
  return useQuery({
    queryKey: ['network', baseUrl],
    queryFn: ({ signal }) => fetchNetwork({ baseUrl, signal }),
    refetchInterval: 15_000,
  });
}

export function useDevicesQuery(baseUrl: string, params: DevicesQueryParams) {
  return useQuery({
    queryKey: ['devices', baseUrl, params],
    queryFn: ({ signal }) => fetchDevices(params, { baseUrl, signal }),
  });
}

export function useDeviceQuery(baseUrl: string, deviceId: string) {
  return useQuery({
    queryKey: ['devices', 'detail', baseUrl, deviceId],
    queryFn: ({ signal }) => fetchDevice(deviceId, { baseUrl, signal }),
    enabled: Boolean(deviceId),
  });
}

export function useDeviceEventsQuery(
  baseUrl: string,
  deviceId: string,
  params: Omit<EventsQueryParams, 'device_id'> = {},
) {
  return useQuery({
    queryKey: ['events', 'device', baseUrl, deviceId, params],
    queryFn: ({ signal }) => fetchDeviceEvents(deviceId, params, { baseUrl, signal }),
    enabled: Boolean(deviceId),
  });
}

export function useEventsQuery(baseUrl: string, params: EventsQueryParams) {
  return useQuery({
    queryKey: ['events', 'all', baseUrl, params],
    queryFn: ({ signal }) => fetchEvents(params, { baseUrl, signal }),
  });
}

export function useTopologyQuery(baseUrl: string) {
  return useQuery({
    queryKey: ['topology', baseUrl],
    queryFn: ({ signal }) => fetchTopology({ baseUrl, signal }),
  });
}

export function useTriggerScanMutation(baseUrl: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => triggerScan({ baseUrl }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['devices'] });
      void queryClient.invalidateQueries({ queryKey: ['events'] });
      void queryClient.invalidateQueries({ queryKey: ['topology'] });
      void queryClient.invalidateQueries({ queryKey: ['network'] });
    },
  });
}
