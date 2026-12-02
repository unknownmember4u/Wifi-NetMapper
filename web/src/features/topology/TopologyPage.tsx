import { useEffect, useMemo, useState } from 'react';
import { Download, RefreshCw } from 'lucide-react';
import { useApiSettings } from '../../app/providers';
import { EmptyState, ErrorState, LoadingState } from '../../components/common/StatePanel';
import {
  useDeviceQuery,
  useDevicesQuery,
  useNetworkQuery,
  useTopologyQuery,
} from '../../hooks/useApiQueries';
import type { ServiceResponse } from '../../types/api';
import { NodeInspectorPanel } from './NodeInspectorPanel';
import { TopologyCanvas } from './TopologyCanvas';
import { TopologyLegend } from './TopologyLegend';
import type { TopologyStatusFilter } from './topologyGraph';

export function TopologyPage() {
  const { apiBaseUrl } = useApiSettings();
  const topologyQuery = useTopologyQuery(apiBaseUrl);
  const devicesQuery = useDevicesQuery(apiBaseUrl, { limit: 200, offset: 0 });
  const networkQuery = useNetworkQuery(apiBaseUrl);

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<TopologyStatusFilter>('all');

  const graph = topologyQuery.data;

  // Clear selection automatically if a live refresh removes the previously selected node.
  useEffect(() => {
    if (selectedNodeId && graph && !graph.nodes[selectedNodeId]) {
      setSelectedNodeId(null);
    }
  }, [graph, selectedNodeId]);

  const { deviceStatusById, deviceServicesById } = useMemo(() => {
    const statusMap = new Map<string, string>();
    const servicesMap = new Map<string, ServiceResponse[]>();
    for (const dev of devicesQuery.data?.devices ?? []) {
      statusMap.set(dev.id, dev.status);
      if (dev.services && dev.services.length > 0) {
        servicesMap.set(dev.id, dev.services);
      }
    }
    return { deviceStatusById: statusMap, deviceServicesById: servicesMap };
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

  const selectedNodeServices = selectedNode
    ? (deviceServicesById.get(selectedNode.id) ??
      (selectedDeviceQuery.isSuccess ? (selectedDeviceQuery.data.services ?? []) : []))
    : [];

  const handleExportJson = () => {
    const blob = new Blob([JSON.stringify(graph, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'wifi-netmapper-topology.json';
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
  };

  return (
    <div className="space-y-4">
      {/* Header summary & manual actions */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="text-xs text-stone-600">
          {graph.node_count} node(s), {graph.edge_count} edge(s) ·{' '}
          {graph.network_context_available
            ? 'Active network context attached'
            : 'Persisted devices only (no active network context)'}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={handleExportJson}
            className="inline-flex items-center gap-1.5 rounded border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 shadow-xs hover:bg-stone-100"
          >
            <Download className="h-3.5 w-3.5" />
            Export JSON
          </button>
          <button
            type="button"
            onClick={() => void topologyQuery.refetch()}
            className="inline-flex items-center gap-1.5 rounded border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 shadow-xs hover:bg-stone-100"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Refresh
          </button>
        </div>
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
              statusFilter={statusFilter}
              deviceStatusById={deviceStatusById}
              localInterfaceState={localInterfaceState}
              onSelectNode={setSelectedNodeId}
              onSearchChange={setSearchQuery}
              onStatusFilterChange={setStatusFilter}
            />

            {selectedNode && (
              <NodeInspectorPanel
                node={selectedNode}
                deviceStatus={selectedNodeStatus}
                statusLoading={
                  devicesQuery.isLoading ||
                  (shouldFetchSelectedDevice && selectedDeviceQuery.isLoading)
                }
                services={selectedNodeServices}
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
