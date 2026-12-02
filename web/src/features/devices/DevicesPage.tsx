import { useState } from 'react';
import { ChevronLeft, ChevronRight, Search } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { StatusBadge } from '../../components/common/StatusBadge';
import { useDevicesQuery } from '../../hooks/useApiQueries';
import type { DeviceStatus } from '../../types/api';

type StatusTab = 'all' | DeviceStatus;

const PAGE_SIZE = 20;

const STATUS_TABS: Array<{ id: StatusTab; label: string }> = [
  { id: 'all', label: 'All' },
  { id: 'online', label: 'Online' },
  { id: 'offline', label: 'Offline' },
  { id: 'unknown', label: 'Unknown' },
];

export function DevicesPage() {
  const { apiBaseUrl } = useApiSettings();
  const [statusFilter, setStatusFilter] = useState<StatusTab>('all');
  const [searchInput, setSearchInput] = useState('');
  const [appliedSearch, setAppliedSearch] = useState('');
  const [page, setPage] = useState(0);

  const offset = page * PAGE_SIZE;

  const devicesQuery = useDevicesQuery(apiBaseUrl, {
    limit: PAGE_SIZE,
    offset,
    status: statusFilter === 'all' ? undefined : statusFilter,
    search: appliedSearch || undefined,
  });

  const handleStatusChange = (next: StatusTab) => {
    setStatusFilter(next);
    setPage(0);
  };

  const handleSearchSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAppliedSearch(searchInput.trim());
    setPage(0);
  };

  const handleClearSearch = () => {
    setSearchInput('');
    setAppliedSearch('');
    setPage(0);
  };

  const total = devicesQuery.data?.pagination.total ?? 0;
  const totalPages = Math.max(1, Math.ceil(total / PAGE_SIZE));

  return (
    <div className="space-y-4">
      {/* Filter & Search Bar */}
      <div className="flex flex-col gap-3 rounded-lg border border-zinc-800 bg-zinc-900/50 p-4 sm:flex-row sm:items-center sm:justify-between">
        <div role="tablist" aria-label="Device status filter" className="flex flex-wrap gap-1.5">
          {STATUS_TABS.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={statusFilter === tab.id}
              onClick={() => handleStatusChange(tab.id)}
              className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
                statusFilter === tab.id
                  ? 'bg-zinc-800 text-zinc-100'
                  : 'text-zinc-400 hover:bg-zinc-800/50 hover:text-zinc-200'
              }`}
            >
              {tab.label}
            </button>
          ))}
        </div>

        <form onSubmit={handleSearchSubmit} className="flex flex-wrap items-center gap-2">
          <div className="relative flex-1 sm:w-64">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
            <input
              type="text"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
              placeholder="Search ID, IP, MAC, vendor..."
              aria-label="Search devices"
              className="w-full rounded-md border border-zinc-700 bg-zinc-950 py-1.5 pr-3 pl-8 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-sky-500 focus:outline-none"
            />
          </div>
          <button
            type="submit"
            className="rounded-md border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs font-medium text-zinc-100 hover:bg-zinc-700"
          >
            Search
          </button>
          {appliedSearch && (
            <button
              type="button"
              onClick={handleClearSearch}
              className="rounded-md border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-400 hover:text-zinc-200"
            >
              Clear
            </button>
          )}
        </form>
      </div>

      {/* Content */}
      {devicesQuery.isLoading ? (
        <LoadingState message="Loading persisted devices..." />
      ) : devicesQuery.isError ? (
        <ErrorState
          title="Failed to load persisted devices"
          message={
            devicesQuery.error instanceof Error
              ? devicesQuery.error.message
              : 'Unexpected API error'
          }
          onRetry={() => void devicesQuery.refetch()}
        />
      ) : devicesQuery.data && devicesQuery.data.devices.length === 0 ? (
        <EmptyState
          title="No persisted devices match"
          description={
            appliedSearch || statusFilter !== 'all'
              ? 'Try clearing the search query or changing the status filter.'
              : 'No devices have been persisted yet. Use "Scan Network" in the header when ready.'
          }
        />
      ) : (
        <div className="overflow-hidden rounded-lg border border-zinc-800 bg-zinc-900/50">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-xs">
              <thead>
                <tr className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                  <th className="px-4 py-3 font-medium">Device ID</th>
                  <th className="px-4 py-3 font-medium">Status</th>
                  <th className="px-4 py-3 font-medium">Hostname(s)</th>
                  <th className="px-4 py-3 font-medium">Vendor</th>
                  <th className="px-4 py-3 font-medium">IP Addresses</th>
                  <th className="px-4 py-3 font-medium">MAC Addresses</th>
                  <th className="px-4 py-3 font-medium">Last Seen</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-800/70">
                {devicesQuery.data?.devices.map((device) => {
                  const ips = device.addresses.map((a) => a.ip);
                  const macs = Array.from(
                    new Set(device.addresses.map((a) => a.mac).filter((m): m is string => Boolean(m))),
                  );

                  return (
                    <tr key={device.id} className="hover:bg-zinc-800/30">
                      <td className="whitespace-nowrap px-4 py-3 font-mono-tabular">
                        <Link
                          to={`/devices/${encodeURIComponent(device.id)}`}
                          className="font-medium text-sky-400 hover:underline"
                        >
                          {device.id}
                        </Link>
                      </td>
                      <td className="whitespace-nowrap px-4 py-3">
                        <StatusBadge status={device.status} />
                      </td>
                      <td className="px-4 py-3 text-zinc-200">
                        {device.hostnames.length > 0 ? device.hostnames.join(', ') : '—'}
                      </td>
                      <td className="px-4 py-3 text-zinc-300">{device.vendor ?? '—'}</td>
                      <td className="px-4 py-3 font-mono-tabular text-zinc-200">
                        {ips.length > 0 ? ips.join(', ') : '—'}
                      </td>
                      <td className="px-4 py-3 font-mono-tabular text-zinc-300">
                        {macs.length > 0 ? macs.join(', ') : '—'}
                      </td>
                      <td className="whitespace-nowrap px-4 py-3 font-mono-tabular text-zinc-400">
                        {device.last_seen_utc}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {/* Pagination Footer */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-zinc-800 px-4 py-3 text-xs text-zinc-400">
            <span>
              Showing {devicesQuery.data?.devices.length ?? 0} of {total} device(s) (page{' '}
              {page + 1} of {totalPages})
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={page === 0}
                onClick={() => setPage((p) => Math.max(0, p - 1))}
                className="inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <ChevronLeft className="h-3.5 w-3.5" />
                Previous
              </button>
              <button
                type="button"
                disabled={offset + PAGE_SIZE >= total}
                onClick={() => setPage((p) => p + 1)}
                className="inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
              >
                Next
                <ChevronRight className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
