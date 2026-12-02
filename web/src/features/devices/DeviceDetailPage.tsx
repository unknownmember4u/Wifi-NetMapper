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
          className="inline-flex items-center gap-1.5 text-xs font-medium text-stone-600 hover:text-stone-900"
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
          <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-stone-200 pb-4">
              <div>
                <h2 className="font-mono-tabular text-base font-semibold text-stone-900">
                  {deviceQuery.data.id}
                </h2>
                <p className="mt-1 text-xs text-stone-500">
                  {deviceQuery.data.vendor ?? 'Unknown vendor'}
                </p>
              </div>
              <StatusBadge status={deviceQuery.data.status} />
            </div>

            <dl className="mt-4 grid grid-cols-1 gap-4 text-xs sm:grid-cols-3">
              <div>
                <dt className="text-stone-500">Hostnames</dt>
                <dd className="mt-1 font-mono-tabular text-stone-800">
                  {deviceQuery.data.hostnames.length > 0
                    ? deviceQuery.data.hostnames.join(', ')
                    : '—'}
                </dd>
              </div>
              <div>
                <dt className="text-stone-500">First Seen</dt>
                <dd className="mt-1 font-mono-tabular text-stone-800">
                  {deviceQuery.data.first_seen_utc}
                </dd>
              </div>
              <div>
                <dt className="text-stone-500">Last Seen</dt>
                <dd className="mt-1 font-mono-tabular text-stone-800">
                  {deviceQuery.data.last_seen_utc}
                </dd>
              </div>
            </dl>
          </section>

          <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
            <h3 className="mb-3 text-sm font-semibold text-stone-900">Persisted Addresses</h3>
            {deviceQuery.data.addresses.length === 0 ? (
              <EmptyState
                title="No persisted addresses"
                description="No IP or MAC address associations were recorded for this device."
              />
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-stone-200 text-stone-500">
                      <th className="pb-2 pr-4 font-medium">IP Address</th>
                      <th className="pb-2 pr-4 font-medium">MAC Address</th>
                      <th className="pb-2 pr-4 font-medium">Interface</th>
                      <th className="pb-2 pr-4 font-medium">First Seen</th>
                      <th className="pb-2 font-medium">Last Seen</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-stone-200/80">
                    {deviceQuery.data.addresses.map((addr) => (
                      <tr key={`${addr.ip}-${addr.mac ?? 'none'}`}>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-800">{addr.ip}</td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-700">
                          {addr.mac ?? '—'}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-700">
                          {addr.interface ?? '—'}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-500">
                          {addr.first_seen_utc}
                        </td>
                        <td className="py-2 font-mono-tabular text-stone-500">
                          {addr.last_seen_utc}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
            <h3 className="mb-3 text-sm font-semibold text-stone-900">Discovered Services</h3>
            {!deviceQuery.data.services || deviceQuery.data.services.length === 0 ? (
              <EmptyState
                title="No discovered services"
                description="No open TCP ports or mDNS services were observed for this device."
              />
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-stone-200 text-stone-500">
                      <th className="pb-2 pr-4 font-medium">Protocol</th>
                      <th className="pb-2 pr-4 font-medium">Port</th>
                      <th className="pb-2 pr-4 font-medium">Service</th>
                      <th className="pb-2 font-medium">Last Seen</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-stone-200/80">
                    {deviceQuery.data.services.map((svc) => (
                      <tr key={`${svc.protocol}-${svc.port}`}>
                        <td className="py-2 pr-4 font-mono-tabular uppercase text-stone-700">
                          {svc.protocol}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-900">{svc.port}</td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-800">
                          {svc.name ?? '—'}
                        </td>
                        <td className="py-2 font-mono-tabular text-stone-500">
                          {svc.last_seen_utc}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
            <h3 className="mb-3 text-sm font-semibold text-stone-900">Device Event History</h3>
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
                    <tr className="border-b border-stone-200 text-stone-500">
                      <th className="pb-2 pr-4 font-medium">Timestamp</th>
                      <th className="pb-2 pr-4 font-medium">Event Type</th>
                      <th className="pb-2 font-medium">Metadata</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-stone-200/80">
                    {eventsQuery.data?.events.map((ev) => (
                      <tr key={ev.id}>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-500">
                          {ev.timestamp_utc}
                        </td>
                        <td className="py-2 pr-4 font-mono-tabular text-stone-800">
                          {ev.event_type}
                        </td>
                        <td className="py-2 font-mono-tabular text-stone-600">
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
