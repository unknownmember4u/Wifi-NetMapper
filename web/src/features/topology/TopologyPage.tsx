import { RefreshCw } from 'lucide-react';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import { useTopologyQuery } from '../../hooks/useApiQueries';

export function TopologyPage() {
  const { apiBaseUrl } = useApiSettings();
  const topologyQuery = useTopologyQuery(apiBaseUrl);

  if (topologyQuery.isLoading) {
    return <LoadingState message="Loading topology graph..." />;
  }

  if (topologyQuery.isError) {
    return (
      <ErrorState
        title="Unable to load topology"
        message={
          topologyQuery.error instanceof Error
            ? topologyQuery.error.message
            : 'Failed to query /api/topology'
        }
        onRetry={() => void topologyQuery.refetch()}
      />
    );
  }

  const graph = topologyQuery.data;
  if (!graph) {
    return null;
  }

  const nodes = Object.values(graph.nodes);
  const edges = Object.values(graph.edges);

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="text-xs text-zinc-400">
          Topology foundation view ({graph.node_count} node(s), {graph.edge_count} edge(s)) ·{' '}
          {graph.network_context_available
            ? 'Active network context attached'
            : 'Persisted devices only (no active network context)'}
        </div>
        <button
          type="button"
          onClick={() => void topologyQuery.refetch()}
          className="inline-flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-800"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          Refresh
        </button>
      </div>

      {nodes.length === 0 ? (
        <EmptyState
          title="No topology nodes available"
          description="Trigger a scan or wait for live monitoring to discover devices before inspecting topology."
        />
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
            <h2 className="mb-3 text-sm font-semibold text-zinc-200">Nodes ({nodes.length})</h2>
            <div className="space-y-2 text-xs">
              {nodes.map((node) => (
                <div
                  key={node.id}
                  className="rounded border border-zinc-800 bg-zinc-950/80 px-3 py-2.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="break-all font-mono-tabular font-medium text-zinc-100">
                      {node.id}
                    </span>
                    <span className="rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-300 uppercase">
                      {node.kind}
                    </span>
                  </div>
                  <div className="mt-1.5 break-all font-mono-tabular text-zinc-400">
                    IPs: {node.ip_addresses.length > 0 ? node.ip_addresses.join(', ') : '—'}
                    {node.mac_addresses.length > 0 && ` · MACs: ${node.mac_addresses.join(', ')}`}
                  </div>
                </div>
              ))}
            </div>
          </section>

          <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
            <h2 className="mb-3 text-sm font-semibold text-zinc-200">
              Evidence-Backed Edges ({edges.length})
            </h2>
            {edges.length === 0 ? (
              <EmptyState
                title="No verified edges"
                description="Edges are only created when direct kernel routing or L2 reachability evidence exists."
              />
            ) : (
              <div className="space-y-2 text-xs">
                {edges.map((edge) => (
                  <div
                    key={edge.id}
                    className="rounded border border-zinc-800 bg-zinc-950/80 px-3 py-2.5"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="break-all font-mono-tabular text-zinc-200">
                        {edge.source} → {edge.target}
                      </span>
                      <span className="font-mono-tabular text-emerald-400">
                        {Math.round(edge.confidence.value * 100)}% {edge.relation}
                      </span>
                    </div>
                    <div className="mt-1 text-zinc-400">Type: {edge.edge_type}</div>
                    {edge.evidence.map((ev, idx) => (
                      <div key={idx} className="mt-1 text-zinc-500">
                        [{ev.source}] {ev.detail}
                      </div>
                    ))}
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
