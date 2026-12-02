import { useState } from 'react';
import { ChevronLeft, ChevronRight, RefreshCw } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useApiSettings, useLiveEvents } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { StatusBadge } from '../../components/common/StatusBadge';
import { useEventsQuery } from '../../hooks/useApiQueries';

const PAGE_SIZE = 25;

export function EventsPage() {
  const { apiBaseUrl } = useApiSettings();
  const { status: wsStatus, liveEvents, reconnect, clearLiveEvents } = useLiveEvents();
  const [changesOnly, setChangesOnly] = useState(true);
  const [page, setPage] = useState(0);

  const offset = page * PAGE_SIZE;
  const eventsQuery = useEventsQuery(apiBaseUrl, {
    limit: PAGE_SIZE,
    offset,
    changes_only: changesOnly,
  });

  return (
    <div className="space-y-6">
      {/* Live WebSocket Session Stream */}
      <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <h2 className="text-sm font-semibold text-zinc-200">Live WebSocket Stream</h2>
            <StatusBadge status={wsStatus} />
          </div>
          <div className="flex items-center gap-2 text-xs">
            <button
              type="button"
              onClick={reconnect}
              className="inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Reconnect
            </button>
            {liveEvents.length > 0 && (
              <button
                type="button"
                onClick={clearLiveEvents}
                className="rounded border border-zinc-800 px-2.5 py-1 text-zinc-400 hover:text-zinc-200"
              >
                Clear ({liveEvents.length})
              </button>
            )}
          </div>
        </div>

        {liveEvents.length === 0 ? (
          <p className="mt-3 text-xs text-zinc-400">
            Listening for live monitoring events on <code className="font-mono-tabular">/ws</code>.
            New device arrivals, changes, and offline transitions appear here in real time.
          </p>
        ) : (
          <div className="mt-3 max-h-56 space-y-1.5 overflow-y-auto text-xs">
            {liveEvents.map((ev, idx) => (
              <div
                key={`${ev.timestamp}-${ev.event_type}-${idx}`}
                className="flex flex-wrap items-center justify-between gap-2 rounded border border-zinc-800 bg-zinc-950 px-3 py-2 font-mono-tabular"
              >
                <span className="text-zinc-400">{ev.timestamp_utc}</span>
                <span className="text-sky-300">{ev.event_type}</span>
                <span className="text-zinc-200">{ev.device_id ?? 'system'}</span>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Persisted Events */}
      <section className="rounded-lg border border-zinc-800 bg-zinc-900/50">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 px-4 py-3">
          <h2 className="text-sm font-semibold text-zinc-200">Persisted Event History</h2>
          <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-zinc-300">
            <input
              type="checkbox"
              checked={changesOnly}
              onChange={(e) => {
                setChangesOnly(e.target.checked);
                setPage(0);
              }}
              className="rounded border-zinc-700 bg-zinc-950"
            />
            Semantic state changes only
          </label>
        </div>

        <div className="p-4">
          {eventsQuery.isLoading ? (
            <LoadingState message="Loading persisted events..." />
          ) : eventsQuery.isError ? (
            <ErrorState
              title="Failed to load event history"
              message={
                eventsQuery.error instanceof Error
                  ? eventsQuery.error.message
                  : 'Unexpected API error'
              }
              onRetry={() => void eventsQuery.refetch()}
            />
          ) : eventsQuery.data && eventsQuery.data.events.length === 0 ? (
            <EmptyState
              title="No persisted events found"
              description="No monitoring events matched the current filter."
            />
          ) : (
            <>
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-zinc-800 text-zinc-400">
                      <th className="pb-2 pr-4 font-medium">Timestamp</th>
                      <th className="pb-2 pr-4 font-medium">Event Type</th>
                      <th className="pb-2 pr-4 font-medium">Device ID</th>
                      <th className="pb-2 font-medium">Metadata</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800/70">
                    {eventsQuery.data?.events.map((ev) => (
                      <tr key={ev.id} className="hover:bg-zinc-800/30">
                        <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular text-zinc-400">
                          {ev.timestamp_utc}
                        </td>
                        <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular text-zinc-200">
                          {ev.event_type}
                        </td>
                        <td className="whitespace-nowrap py-2.5 pr-4 font-mono-tabular">
                          {ev.device_id ? (
                            <Link
                              to={`/devices/${encodeURIComponent(ev.device_id)}`}
                              className="text-sky-400 hover:underline"
                            >
                              {ev.device_id}
                            </Link>
                          ) : (
                            <span className="text-zinc-500">—</span>
                          )}
                        </td>
                        <td className="max-w-lg truncate py-2.5 font-mono-tabular text-zinc-400">
                          {JSON.stringify(ev.metadata)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>

              <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-zinc-800 pt-3 text-xs text-zinc-400">
                <span>
                  Returned {eventsQuery.data?.returned ?? 0} event(s) (page {page + 1})
                </span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={page === 0}
                    onClick={() => setPage((p) => Math.max(0, p - 1))}
                    className="inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                  >
                    <ChevronLeft className="h-3.5 w-3.5" />
                    Previous
                  </button>
                  <button
                    type="button"
                    disabled={(eventsQuery.data?.returned ?? 0) < PAGE_SIZE}
                    onClick={() => setPage((p) => p + 1)}
                    className="inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                  >
                    Next
                    <ChevronRight className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            </>
          )}
        </div>
      </section>
    </div>
  );
}
