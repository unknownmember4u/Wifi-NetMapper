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
              className="inline-flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-800"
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
        <p className="text-xs text-zinc-400">
          Active routing and interface configuration reported by the daemon.
        </p>
        <button
          type="button"
          onClick={() => void networkQuery.refetch()}
          className="inline-flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-800"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          Refresh
        </button>
      </div>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
          <div className="mb-4 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-200">Active Interface</h2>
            <StatusBadge status={data.interface.state} />
          </div>
          <dl className="grid grid-cols-2 gap-y-3 text-xs">
            <dt className="text-zinc-400">Interface Name</dt>
            <dd className="font-mono-tabular text-zinc-100">{data.interface.name}</dd>
            <dt className="text-zinc-400">Interface Index</dt>
            <dd className="font-mono-tabular text-zinc-200">
              {data.interface.index !== null ? data.interface.index : '—'}
            </dd>
            <dt className="text-zinc-400">MAC Address</dt>
            <dd className="font-mono-tabular text-zinc-200">{data.interface.mac ?? '—'}</dd>
            <dt className="text-zinc-400">Primary Address</dt>
            <dd className="font-mono-tabular text-zinc-200">{data.address}</dd>
            <dt className="text-zinc-400">Subnet (CIDR)</dt>
            <dd className="font-mono-tabular text-zinc-200">{data.subnet}</dd>
            <dt className="text-zinc-400">Default Gateway</dt>
            <dd className="font-mono-tabular text-zinc-200">{data.gateway}</dd>
          </dl>
        </section>

        <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
          <h2 className="mb-4 text-sm font-semibold text-zinc-200">Assigned Interface Addresses</h2>
          <div className="space-y-4 text-xs">
            <div>
              <h3 className="mb-1.5 font-medium text-zinc-400">IPv4 Addresses</h3>
              {data.interface.ipv4.length === 0 ? (
                <p className="text-zinc-500">None assigned</p>
              ) : (
                <ul className="space-y-1 font-mono-tabular text-zinc-200">
                  {data.interface.ipv4.map((ip) => (
                    <li key={ip} className="rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
                      {ip}
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <div>
              <h3 className="mb-1.5 font-medium text-zinc-400">IPv6 Addresses</h3>
              {data.interface.ipv6.length === 0 ? (
                <p className="text-zinc-500">None assigned</p>
              ) : (
                <ul className="space-y-1 font-mono-tabular text-zinc-200">
                  {data.interface.ipv6.map((ip) => (
                    <li
                      key={ip}
                      className="break-all rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5"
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
    </div>
  );
}
