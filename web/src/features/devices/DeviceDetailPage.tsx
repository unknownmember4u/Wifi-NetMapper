import { ArrowLeft } from 'lucide-react';
import { Link, useParams } from 'react-router-dom';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { StatusBadge } from '../../components/common/StatusBadge';
import { useDeviceEventsQuery, useDeviceQuery } from '../../hooks/useApiQueries';

export function DeviceDetailPage() {
  const { id } = useParams<{ id: string }>();
  const deviceId = id ? decodeURIComponent(id) : '';
  const { apiBaseUrl } = useApiSettings();

  const deviceQuery = useDeviceQuery(apiBaseUrl, deviceId);
  const eventsQuery = useDeviceEventsQuery(apiBaseUrl, deviceId, { limit: 25, offset: 0 });

  return (
    <div className="space-y-6">
      <div>
        <Link
          to="/devices"
          className="inline-flex items-center gap-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-200"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back to Devices
        </Link>
      </div>

      {deviceQuery.isLoading ? (
        <LoadingState message="Loading device details..." />
      ) : deviceQuery.isError ? (
        <ErrorState
          title="Unable to load device"
          message={
            deviceQuery.error instanceof Error
              ? deviceQuery.error.message
              : 'Device not found or backend unavailable.'
          }
          onRetry={() => void deviceQuery.refetch()}
        />
      ) : deviceQuery.data ? (
        <>
          <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 pb-4">
              <div>
                <h2 className="font-mono-tabular text-base font-semibold text-zinc-100">
                  {deviceQuery.data.id}
                </h2>
                <p className="mt-1 text-xs text-zinc-400">
                  {deviceQuery.data.vendor ?? 'Unknown vendor'}
                </p>
              </div>
              <StatusBadge status={deviceQuery.data.status} />
            </div>

            <dl className="mt-4 grid grid-cols-1 gap-4 text-xs sm:grid-cols-3">
              <div>
                <dt className="text-zinc-400">Hostnames</dt>
                <dd className="mt-1 font-mono-tabular text-zinc-200">
                  {deviceQuery.data.hostnames.length > 0
                    ? deviceQuery.data.hostnames.join(', ')
                    : '—'}
                </dd>
              </div>
              <div>
                <dt className="text-zinc-400">First Seen</dt>
                <dd className="mt-1 font-mono-tabular text-zinc-200">
                  {deviceQuery.data.first_seen_utc}
                </dd>
              </div>
              <div>
                <dt className="text-zinc-400">Last Seen</dt>
                <dd className="mt-1 font-mono-tabular text-zinc-200">
                  {deviceQuery.data.last_seen_utc}
                </dd>
              </div>
            </dl>
          </section>

          <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
            <h3 className="mb-3 text-sm font-semibold text-zinc-200">Persisted Addresses</h3>
            {deviceQuery.data.addresses.length === 0 ? (
              <EmptyState
                title="No persisted addresses"
                description="No IP or MAC address associations were recorded for this device."
              />
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-zinc-800 text-zinc-400">
                      <th className="pb-2 pr-4 font-medium">IP Address</th>
                      <th className="pb-2 pr-4 font-medium">MAC Address</th>
                      <th className="pb-2 pr-4 font-medium">Interface</th>
                      <th className="pb-2 pr-4 font-medium">First Seen</th>
                      <th className="pb-2 font-medium">Last Seen</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800/70">
                    {deviceQuery.data.addresses.map((addr) => (
                      <tr key={`${addr.ip}-${addr.mac ?? 'none'}`}>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-200">{addr.ip}</td>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-300">
                          {addr.mac ?? '—'}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-300">
                          {addr.interface ?? '—'}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-400">
                          {addr.first_seen_utc}
                        </td>
                        <td className="py-2 font-mono-tabular text-zinc-400">
                          {addr.last_seen_utc}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
            <h3 className="mb-3 text-sm font-semibold text-zinc-200">Device Event History</h3>
            {eventsQuery.isLoading ? (
              <LoadingState message="Loading device events..." />
            ) : eventsQuery.isError ? (
              <ErrorState
                title="Failed to load device events"
                message={
                  eventsQuery.error instanceof Error
                    ? eventsQuery.error.message
                    : 'Unexpected error'
                }
              />
            ) : eventsQuery.data && eventsQuery.data.events.length === 0 ? (
              <EmptyState
                title="No device events"
                description="No monitoring or observation events recorded for this device."
              />
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-zinc-800 text-zinc-400">
                      <th className="pb-2 pr-4 font-medium">Timestamp</th>
                      <th className="pb-2 pr-4 font-medium">Event Type</th>
                      <th className="pb-2 font-medium">Metadata</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800/70">
                    {eventsQuery.data?.events.map((ev) => (
                      <tr key={ev.id}>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-400">
                          {ev.timestamp_utc}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-zinc-200">
                          {ev.event_type}
                        </td>
                        <td className="py-2 font-mono-tabular text-zinc-400">
                          {JSON.stringify(ev.metadata)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      ) : null}
    </div>
  );
}
