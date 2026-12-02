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
      <section className="rounded-lg border border-stone-200 bg-white p-4 shadow-xs">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <h2 className="text-sm font-semibold text-stone-900">Live WebSocket Stream</h2>
            <StatusBadge status={wsStatus} />
          </div>
          <div className="flex items-center gap-2 text-xs">
            <button
              type="button"
              onClick={reconnect}
              className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1 text-stone-700 hover:bg-stone-100"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Reconnect
            </button>
            {liveEvents.length > 0 && (
              <button
                type="button"
                onClick={clearLiveEvents}
                className="rounded border border-stone-300 bg-white px-2.5 py-1 text-stone-600 hover:bg-stone-100 hover:text-stone-900"
              >
                Clear ({liveEvents.length})
              </button>
            )}
          </div>
        </div>

        {liveEvents.length === 0 ? (
          <p className="mt-3 text-xs text-stone-500">
            Listening for live monitoring events on <code className="font-mono-tabular text-stone-700">/ws</code>.
            New device arrivals, changes, and offline transitions appear here in real time.
          </p>
        ) : (
          <div className="mt-3 max-h-56 space-y-1.5 overflow-y-auto text-xs">
            {liveEvents.map((ev, idx) => (
              <div
                key={`${ev.timestamp}-${ev.event_type}-${idx}`}
                className="flex flex-wrap items-center justify-between gap-2 rounded border border-stone-200 bg-[#fbfaf7] px-3 py-2 font-mono-tabular"
              >
                <span className="text-stone-500">{ev.timestamp_utc}</span>
                <span className="font-medium text-sky-700">{ev.event_type}</span>
                <span className="text-stone-800">{ev.device_id ?? 'system'}</span>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Persisted Events */}
      <section className="rounded-lg border border-stone-200 bg-white shadow-xs">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-stone-200 px-4 py-3">
          <h2 className="text-sm font-semibold text-stone-900">Persisted Event History</h2>
          <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-stone-700">
            <input
              type="checkbox"
              checked={changesOnly}
              onChange={(e) => {
                setChangesOnly(e.target.checked);
                setPage(0);
              }}
              className="rounded border-stone-300 bg-white accent-sky-700"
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
                        <td className="max-w-lg truncate py-2.5 font-mono-tabular text-stone-600">
                          {JSON.stringify(ev.metadata)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>

              <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-stone-200 pt-3 text-xs text-stone-600">
                <span>
                  Returned {eventsQuery.data?.returned ?? 0} event(s) (page {page + 1})
                </span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={page === 0}
                    onClick={() => setPage((p) => Math.max(0, p - 1))}
                    className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1 text-stone-700 hover:bg-stone-100 disabled:opacity-40"
                  >
                    <ChevronLeft className="h-3.5 w-3.5" />
                    Previous
                  </button>
                  <button
                    type="button"
                    disabled={(eventsQuery.data?.returned ?? 0) < PAGE_SIZE}
                    onClick={() => setPage((p) => p + 1)}
                    className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1 text-stone-700 hover:bg-stone-100 disabled:opacity-40"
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
