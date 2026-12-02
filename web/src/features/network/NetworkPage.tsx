import { RefreshCw } from 'lucide-react';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { StatusBadge } from '../../components/common/StatusBadge';
import { useNetworkQuery } from '../../hooks/useApiQueries';
import { ApiClientError } from '../../lib/api-client';

export function NetworkPage() {
  const { apiBaseUrl } = useApiSettings();
  const networkQuery = useNetworkQuery(apiBaseUrl);

  if (networkQuery.isLoading) {
    return <LoadingState message="Loading active network interface context..." />;
  }

  if (networkQuery.isError) {
    const err = networkQuery.error;
    const isUnavailable = err instanceof ApiClientError && err.code === 'network_unavailable';
    if (isUnavailable) {
      return (
        <div className="space-y-4">
          <EmptyState
            title="No Active Network Context"
            description="No active Linux interface with a default IPv4 route was detected. Connect to a Wi-Fi or wired network and retry."
          />
          <div>
            <button
              type="button"
              onClick={() => void networkQuery.refetch()}
              className="inline-flex items-center gap-1.5 rounded border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 shadow-xs hover:bg-stone-100"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Retry Detection
            </button>
          </div>
        </div>
      );
    }

    return (
      <ErrorState
        title="Unable to fetch network context"
        message={err instanceof Error ? err.message : 'Unexpected API error'}
        onRetry={() => void networkQuery.refetch()}
      />
    );
  }

  const data = networkQuery.data;
  if (!data) {
    return null;
  }

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-xs text-stone-600">
          Active routing and interface configuration reported by the daemon.
        </p>
        <button
          type="button"
          onClick={() => void networkQuery.refetch()}
          className="inline-flex items-center gap-1.5 rounded border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 shadow-xs hover:bg-stone-100"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          Refresh
        </button>
      </div>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
          <div className="mb-4 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-stone-900">Active Interface</h2>
            <StatusBadge status={data.interface.state} />
          </div>
          <dl className="grid grid-cols-2 gap-y-3 text-xs">
            <dt className="text-stone-500">Interface Name</dt>
            <dd className="font-mono-tabular text-stone-900">{data.interface.name}</dd>
            <dt className="text-stone-500">Interface Index</dt>
            <dd className="font-mono-tabular text-stone-800">
              {data.interface.index !== null ? data.interface.index : '—'}
            </dd>
            <dt className="text-stone-500">MAC Address</dt>
            <dd className="font-mono-tabular text-stone-800">{data.interface.mac ?? '—'}</dd>
            <dt className="text-stone-500">Primary Address</dt>
            <dd className="font-mono-tabular text-stone-800">{data.address}</dd>
            <dt className="text-stone-500">Subnet (CIDR)</dt>
            <dd className="font-mono-tabular text-stone-800">{data.subnet}</dd>
            <dt className="text-stone-500">Default Gateway</dt>
            <dd className="font-mono-tabular text-stone-800">{data.gateway}</dd>
          </dl>
        </section>

        <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
          <h2 className="mb-4 text-sm font-semibold text-stone-900">Assigned Interface Addresses</h2>
          <div className="space-y-4 text-xs">
            <div>
              <h3 className="mb-1.5 font-medium text-stone-600">IPv4 Addresses</h3>
              {data.interface.ipv4.length === 0 ? (
                <p className="text-stone-500">None assigned</p>
              ) : (
                <ul className="space-y-1 font-mono-tabular text-stone-800">
                  {data.interface.ipv4.map((ip) => (
                    <li key={ip} className="rounded border border-stone-200 bg-[#fbfaf7] px-2.5 py-1.5">
                      {ip}
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <div>
              <h3 className="mb-1.5 font-medium text-stone-600">IPv6 Addresses</h3>
              {data.interface.ipv6.length === 0 ? (
                <p className="text-stone-500">None assigned</p>
              ) : (
                <ul className="space-y-1 font-mono-tabular text-stone-800">
                  {data.interface.ipv6.map((ip) => (
                    <li
                      key={ip}
                      className="break-all rounded border border-stone-200 bg-[#fbfaf7] px-2.5 py-1.5"
                    >
                      {ip}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        </section>
      </div>

      {data.wireless && (
        <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
          <h2 className="mb-4 text-sm font-semibold text-stone-900">Wireless Radio Telemetry</h2>
          <dl className="grid grid-cols-1 gap-4 text-xs sm:grid-cols-3 lg:grid-cols-6">
            <div>
              <dt className="text-stone-500">SSID</dt>
              <dd className="mt-1 font-mono-tabular text-stone-900">{data.wireless.ssid ?? '—'}</dd>
            </div>
            <div>
              <dt className="text-stone-500">BSSID</dt>
              <dd className="mt-1 break-all font-mono-tabular text-stone-800">
                {data.wireless.bssid ?? '—'}
              </dd>
            </div>
            <div>
              <dt className="text-stone-500">Signal Level</dt>
              <dd className="mt-1 font-mono-tabular text-stone-800">
                {data.wireless.signal_dbm !== null ? `${data.wireless.signal_dbm} dBm` : '—'}
              </dd>
            </div>
            <div>
              <dt className="text-stone-500">Link Quality</dt>
              <dd className="mt-1 font-mono-tabular text-stone-800">
                {data.wireless.link_quality !== null ? `${data.wireless.link_quality} / 70` : '—'}
              </dd>
            </div>
            <div>
              <dt className="text-stone-500">Frequency</dt>
              <dd className="mt-1 font-mono-tabular text-stone-800">
                {data.wireless.frequency_mhz !== null ? `${data.wireless.frequency_mhz} MHz` : '—'}
              </dd>
            </div>
            <div>
              <dt className="text-stone-500">TX Bitrate</dt>
              <dd className="mt-1 font-mono-tabular text-stone-800">
                {data.wireless.tx_bitrate ?? '—'}
              </dd>
            </div>
          </dl>
        </section>
      )}
    </div>
  );
}
