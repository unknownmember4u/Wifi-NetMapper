import { RefreshCw } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useApiSettings, useLiveEvents } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { StatusBadge } from '../../components/common/StatusBadge';
import {
  useDevicesQuery,
  useEventsQuery,
  useHealthQuery,
  useNetworkQuery,
} from '../../hooks/useApiQueries';
import { ApiClientError } from '../../lib/api-client';

function formatRefreshTime(timestampMs: number): string {
  if (!timestampMs) {
    return 'Never';
  }
  return new Date(timestampMs).toLocaleTimeString([], {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

export function DashboardPage() {
  const { apiBaseUrl } = useApiSettings();
  const { status: wsStatus, liveEvents } = useLiveEvents();

  const healthQuery = useHealthQuery(apiBaseUrl);
  const networkQuery = useNetworkQuery(apiBaseUrl);
  const totalDevicesQuery = useDevicesQuery(apiBaseUrl, { limit: 1, offset: 0 });
  const onlineDevicesQuery = useDevicesQuery(apiBaseUrl, { limit: 1, offset: 0, status: 'online' });
  const offlineDevicesQuery = useDevicesQuery(apiBaseUrl, {
    limit: 1,
    offset: 0,
    status: 'offline',
  });
  const unknownDevicesQuery = useDevicesQuery(apiBaseUrl, {
    limit: 1,
    offset: 0,
    status: 'unknown',
  });
  const eventsQuery = useEventsQuery(apiBaseUrl, { limit: 8, offset: 0, changes_only: true });

  const lastUpdatedMs = Math.max(
    healthQuery.dataUpdatedAt,
    networkQuery.dataUpdatedAt,
    totalDevicesQuery.dataUpdatedAt,
    eventsQuery.dataUpdatedAt,
  );

  const isInitialLoading =
    healthQuery.isLoading && totalDevicesQuery.isLoading && eventsQuery.isLoading;

  const backendUnavailable =
    healthQuery.isError &&
    healthQuery.error instanceof ApiClientError &&
    (healthQuery.error.isNetworkError || healthQuery.error.isTimeout);

  const handleRefreshAll = () => {
    void healthQuery.refetch();
    void networkQuery.refetch();
    void totalDevicesQuery.refetch();
    void onlineDevicesQuery.refetch();
    void offlineDevicesQuery.refetch();
    void unknownDevicesQuery.refetch();
    void eventsQuery.refetch();
  };

  if (isInitialLoading) {
    return <LoadingState message="Connecting to WiFi-NetMapper daemon..." />;
  }

  if (backendUnavailable) {
    return (
      <ErrorState
        title="Backend Disconnected"
        message={healthQuery.error.message}
        onRetry={handleRefreshAll}
      />
    );
  }

  const networkUnavailableMsg =
    networkQuery.error instanceof ApiClientError
      ? networkQuery.error.message
      : 'Active network context unavailable.';

  const deviceStatsError =
    totalDevicesQuery.error ??
    onlineDevicesQuery.error ??
    offlineDevicesQuery.error ??
    unknownDevicesQuery.error;

  return (
    <div className="space-y-6">
      {/* Top action/status bar */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="text-xs text-stone-600">
          Last successful refresh:{' '}
          <span className="font-mono-tabular text-stone-900">
            {formatRefreshTime(lastUpdatedMs)}
          </span>
          <span className="mx-2 text-stone-300">|</span>
          Live stream: <span className="text-stone-900">{wsStatus}</span>
          {liveEvents.length > 0 && (
            <span className="ml-2 text-sky-700">({liveEvents.length} live event(s) in session)</span>
          )}
        </div>
        <button
          type="button"
          onClick={handleRefreshAll}
          className="inline-flex items-center gap-1.5 rounded border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 shadow-xs hover:bg-stone-100"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          Refresh
        </button>
      </div>

      {deviceStatsError && (
        <ErrorState
          title="Unable to load device counts"
          message={
            deviceStatsError instanceof Error
              ? deviceStatsError.message
              : 'Failed to query persisted device totals.'
          }
          onRetry={handleRefreshAll}
        />
      )}

      {/* Summary Cards */}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <div className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <p className="text-xs font-medium text-stone-500">Total Persisted Devices</p>
          <p className="mt-2 font-mono-tabular text-2xl font-semibold text-stone-900">
            {totalDevicesQuery.isSuccess ? totalDevicesQuery.data.pagination.total : '—'}
          </p>
        </div>
        <div className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <p className="text-xs font-medium text-stone-500">Online Devices</p>
          <p className="mt-2 font-mono-tabular text-2xl font-semibold text-emerald-700">
            {onlineDevicesQuery.isSuccess ? onlineDevicesQuery.data.pagination.total : '—'}
          </p>
        </div>
        <div className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <p className="text-xs font-medium text-stone-500">Offline Devices</p>
          <p className="mt-2 font-mono-tabular text-2xl font-semibold text-rose-700">
            {offlineDevicesQuery.isSuccess ? offlineDevicesQuery.data.pagination.total : '—'}
          </p>
        </div>
        <div className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <p className="text-xs font-medium text-stone-500">Unknown-Status Devices</p>
          <p className="mt-2 font-mono-tabular text-2xl font-semibold text-stone-700">
            {unknownDevicesQuery.isSuccess ? unknownDevicesQuery.data.pagination.total : '—'}
          </p>
        </div>
      </div>

      {/* Health & Network Context */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-stone-900">Backend Health</h2>
            {healthQuery.isSuccess ? (
              <StatusBadge status={healthQuery.data.status} />
            ) : (
              <StatusBadge status="offline" label="Error" />
            )}
          </div>
          {healthQuery.isSuccess ? (
            <dl className="grid grid-cols-2 gap-y-2 text-xs">
              <dt className="text-stone-500">Service Status</dt>
              <dd className="font-mono-tabular text-stone-800">{healthQuery.data.status}</dd>
              <dt className="text-stone-500">Database</dt>
              <dd className="font-mono-tabular text-stone-800">{healthQuery.data.database}</dd>
              <dt className="text-stone-500">API Version</dt>
              <dd className="font-mono-tabular text-stone-800">v{healthQuery.data.version}</dd>
              <dt className="text-stone-500">Endpoint</dt>
              <dd className="truncate font-mono-tabular text-stone-700">{apiBaseUrl}</dd>
            </dl>
          ) : (
            <ErrorState
              title="Health check failed"
              message={
                healthQuery.error instanceof Error
                  ? healthQuery.error.message
                  : 'Unable to reach /api/health'
              }
            />
          )}
        </section>

        <section className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-stone-900">Active Network Context</h2>
            {networkQuery.isSuccess ? (
              <StatusBadge status={networkQuery.data.interface.state} />
            ) : (
              <StatusBadge status="unknown" label="Unavailable" />
            )}
          </div>
          {networkQuery.isLoading ? (
            <LoadingState message="Inspecting network context..." />
          ) : networkQuery.isSuccess ? (
            <dl className="grid grid-cols-2 gap-y-2 text-xs">
              <dt className="text-stone-500">Interface</dt>
              <dd className="font-mono-tabular text-stone-800">
                {networkQuery.data.interface.name}
              </dd>
              <dt className="text-stone-500">Local IP Address</dt>
              <dd className="font-mono-tabular text-stone-800">{networkQuery.data.address}</dd>
              <dt className="text-stone-500">Subnet</dt>
              <dd className="font-mono-tabular text-stone-800">{networkQuery.data.subnet}</dd>
              <dt className="text-stone-500">Default Gateway</dt>
              <dd className="font-mono-tabular text-stone-800">{networkQuery.data.gateway}</dd>
              {networkQuery.data.wireless && (
                <>
                  <dt className="text-stone-500">Wi-Fi Link</dt>
                  <dd className="font-mono-tabular text-stone-800">
                    {networkQuery.data.wireless.ssid ?? 'Associated'}
                    {networkQuery.data.wireless.signal_dbm !== null &&
                      ` (${networkQuery.data.wireless.signal_dbm} dBm)`}
                  </dd>
                </>
              )}
            </dl>
          ) : (
            <EmptyState title="No Active Network Context" description={networkUnavailableMsg} />
          )}
        </section>
      </div>

      {/* Latest Events */}
      <section className="rounded-lg border border-stone-200 bg-white shadow-xs">
        <div className="flex items-center justify-between border-b border-stone-200 px-4 py-3">
          <h2 className="text-sm font-semibold text-stone-900">Latest Monitoring Events</h2>
          <Link to="/events" className="text-xs font-medium text-sky-700 hover:text-sky-800">
            View all events
          </Link>
        </div>

        <div className="p-4">
          {eventsQuery.isLoading ? (
            <LoadingState message="Loading monitoring events..." />
          ) : eventsQuery.isError ? (
            <ErrorState
              title="Failed to load events"
              message={
                eventsQuery.error instanceof Error
                  ? eventsQuery.error.message
                  : 'Unexpected API error'
              }
              onRetry={() => void eventsQuery.refetch()}
            />
          ) : eventsQuery.data && eventsQuery.data.events.length === 0 ? (
            <EmptyState
              title="No monitoring events recorded"
              description="Run a scan or wait for LiveMonitor to observe device arrivals and state changes."
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-xs">
                <thead>
                  <tr className="border-b border-stone-200 text-stone-500">
                    <th className="pb-2 pr-4 font-medium">Timestamp</th>
                    <th className="pb-2 pr-4 font-medium">Event Type</th>
                    <th className="pb-2 pr-4 font-medium">Device ID</th>
                    <th className="pb-2 font-medium">Metadata</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-stone-200/80">
                  {eventsQuery.data?.events.map((ev) => (
                    <tr key={ev.id} className="hover:bg-stone-50">
                      <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular text-stone-500">
                        {ev.timestamp_utc}
                      </td>
                      <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular text-stone-800">
                        {ev.event_type}
                      </td>
                      <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular">
                        {ev.device_id ? (
                          <Link
                            to={`/devices/${encodeURIComponent(ev.device_id)}`}
                            className="text-sky-700 hover:underline"
                          >
                            {ev.device_id}
                          </Link>
                        ) : (
                          <span className="text-stone-400">—</span>
                        )}
                      </td>
                      <td className="max-w-md truncate py-2.5 font-mono-tabular text-stone-600">
                        {JSON.stringify(ev.metadata)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
