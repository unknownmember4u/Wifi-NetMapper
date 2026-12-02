import { useEffect, useMemo, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import {
  useDeviceQuery,
  useDevicesQuery,
  useNetworkQuery,
  useTopologyQuery,
} from '../../hooks/useApiQueries';
import { NodeInspectorPanel } from './NodeInspectorPanel';
import { TopologyCanvas } from './TopologyCanvas';
import { TopologyLegend } from './TopologyLegend';

export function TopologyPage() {
  const { apiBaseUrl } = useApiSettings();
  const topologyQuery = useTopologyQuery(apiBaseUrl);
  const devicesQuery = useDevicesQuery(apiBaseUrl, { limit: 200, offset: 0 });
  const networkQuery = useNetworkQuery(apiBaseUrl);

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState('');

  const graph = topologyQuery.data;

  // Clear selection automatically if a live refresh removes the previously selected node.
  useEffect(() => {
    if (selectedNodeId && graph && !graph.nodes[selectedNodeId]) {
      setSelectedNodeId(null);
    }
  }, [graph, selectedNodeId]);

  const deviceStatusById = useMemo(() => {
    const map = new Map<string, string>();
    for (const dev of devicesQuery.data?.devices ?? []) {
      map.set(dev.id, dev.status);
    }
    return map;
  }, [devicesQuery.data]);

  const selectedNode = selectedNodeId && graph ? (graph.nodes[selectedNodeId] ?? null) : null;
  const shouldFetchSelectedDevice =
    Boolean(selectedNode) &&
    selectedNode?.kind !== 'local_interface' &&
    !deviceStatusById.has(selectedNode?.id ?? '');

  const selectedDeviceQuery = useDeviceQuery(
    apiBaseUrl,
    shouldFetchSelectedDevice && selectedNode ? selectedNode.id : '',
  );

  if (topologyQuery.isLoading) {
    return <LoadingState message="Loading network topology graph..." />;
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

  if (!graph) {
    return null;
  }

  const allNodes = Object.values(graph.nodes);
  const allEdges = Object.values(graph.edges);
  const localInterfaceState = networkQuery.isSuccess ? networkQuery.data.interface.state : null;

  const selectedNodeStatus = selectedNode
    ? selectedNode.kind === 'local_interface'
      ? localInterfaceState
      : (deviceStatusById.get(selectedNode.id) ??
        (selectedDeviceQuery.isSuccess ? selectedDeviceQuery.data.status : null))
    : null;

  return (
    <div className="space-y-4">
      {/* Header summary & manual refresh */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="text-xs text-zinc-400">
          {graph.node_count} node(s), {graph.edge_count} edge(s) ·{' '}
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

      {allNodes.length === 0 ? (
        <EmptyState
          title="No topology nodes available"
          description="Trigger a scan or wait for live monitoring to discover devices before inspecting topology."
        />
      ) : (
        <>
          <TopologyLegend />

          <div
            className={
              selectedNode
                ? 'grid grid-cols-1 items-start gap-4 lg:grid-cols-[minmax(0,1fr)_360px]'
                : 'block'
            }
          >
            <TopologyCanvas
              topology={graph}
              selectedNodeId={selectedNodeId}
              searchQuery={searchQuery}
              deviceStatusById={deviceStatusById}
              localInterfaceState={localInterfaceState}
              onSelectNode={setSelectedNodeId}
              onSearchChange={setSearchQuery}
            />

            {selectedNode && (
              <NodeInspectorPanel
                node={selectedNode}
                deviceStatus={selectedNodeStatus}
                statusLoading={
                  devicesQuery.isLoading ||
                  (shouldFetchSelectedDevice && selectedDeviceQuery.isLoading)
                }
                allEdges={allEdges}
                onClose={() => setSelectedNodeId(null)}
                onSelectNode={(nextId) => {
                  if (graph.nodes[nextId]) {
                    setSelectedNodeId(nextId);
                  }
                }}
              />
            )}
          </div>
        </>
      )}
    </div>
  );
}
