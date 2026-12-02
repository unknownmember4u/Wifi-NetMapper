import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Background,
  BackgroundVariant,
  type EdgeTypes,
  type NodeTypes,
  type OnNodeDrag,
  type OnNodesChange,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type XYPosition,
} from '@xyflow/react';
import '@xyflow/react/dist/style.css';
import { LocateFixed, Maximize2, RotateCcw, Search, X, ZoomIn, ZoomOut } from 'lucide-react';
import type { TopologyResponse } from '../../types/api';
import { TopologyEdgeView } from './TopologyEdgeView';
import { TopologyNodeCard } from './TopologyNodeCard';
import {
  buildTopologyGraph,
  type TopologyFlowEdge,
  type TopologyFlowNode,
  type TopologyStatusFilter,
} from './topologyGraph';

const nodeTypes: NodeTypes = {
  topologyNode: TopologyNodeCard,
};

const edgeTypes: EdgeTypes = {
  topologyEdge: TopologyEdgeView,
};

interface TopologyCanvasProps {
  topology: TopologyResponse;
  selectedNodeId: string | null;
  searchQuery: string;
  statusFilter: TopologyStatusFilter;
  deviceStatusById: ReadonlyMap<string, string>;
  localInterfaceState: string | null;
  onSelectNode: (nodeId: string | null) => void;
  onSearchChange: (nextQuery: string) => void;
  onStatusFilterChange: (nextFilter: TopologyStatusFilter) => void;
}

function TopologyCanvasInner({
  topology,
  selectedNodeId,
  searchQuery,
  statusFilter,
  deviceStatusById,
  localInterfaceState,
  onSelectNode,
  onSearchChange,
  onStatusFilterChange,
}: TopologyCanvasProps) {
  const reactFlow = useReactFlow<TopologyFlowNode, TopologyFlowEdge>();
  const [positionOverrides, setPositionOverrides] = useState<Map<string, XYPosition>>(
    () => new Map(),
  );
  const lastFittedKeyRef = useRef<string>('');

  const built = useMemo(
    () =>
      buildTopologyGraph(topology, {
        selectedNodeId,
        searchQuery,
        statusFilter,
        deviceStatusById,
        localInterfaceState,
        positionOverrides,
      }),
    [
      topology,
      selectedNodeId,
      searchQuery,
      statusFilter,
      deviceStatusById,
      localInterfaceState,
      positionOverrides,
    ],
  );

  // Sync stateful nodes array with computed graph while letting React Flow handle smooth drag updates.
  const [nodes, setNodes] = useState<TopologyFlowNode[]>(built.nodes);
  useEffect(() => {
    setNodes(built.nodes);
  }, [built.nodes]);

  // Fit viewport cleanly when the set of topology nodes changes (without resetting user pan on simple polls).
  const topologyNodeKeys = useMemo(
    () => Object.keys(topology.nodes).sort().join('|'),
    [topology.nodes],
  );

  useEffect(() => {
    if (!topologyNodeKeys || lastFittedKeyRef.current === topologyNodeKeys) {
      return;
    }
    lastFittedKeyRef.current = topologyNodeKeys;
    const raf = requestAnimationFrame(() => {
      void reactFlow.fitView({ padding: 0.2, duration: 200 });
    });
    return () => cancelAnimationFrame(raf);
  }, [topologyNodeKeys, reactFlow]);

  const onNodesChange: OnNodesChange<TopologyFlowNode> = useCallback((changes) => {
    setNodes((prev) => changes.applyTo(prev));
  }, []);

  const handleNodeDragStop: OnNodeDrag<TopologyFlowNode> = useCallback((_event, draggedNode) => {
    setPositionOverrides((prev) => {
      const next = new Map(prev);
      next.set(draggedNode.id, draggedNode.position);
      return next;
    });
  }, []);

  const handleZoomIn = useCallback(() => {
    void reactFlow.zoomIn({ duration: 150 });
  }, [reactFlow]);

  const handleZoomOut = useCallback(() => {
    void reactFlow.zoomOut({ duration: 150 });
  }, [reactFlow]);

  const handleFitView = useCallback(() => {
    void reactFlow.fitView({ padding: 0.2, duration: 200 });
  }, [reactFlow]);

  const handleResetView = useCallback(() => {
    setPositionOverrides(new Map());
    requestAnimationFrame(() => {
      void reactFlow.fitView({ padding: 0.2, duration: 250 });
    });
  }, [reactFlow]);

  const handleFocusMatch = useCallback(() => {
    if (built.matchingNodeIds.length === 0) {
      return;
    }
    const targetId = built.matchingNodeIds[0];
    onSelectNode(targetId);
    const targetNode = nodes.find((n) => n.id === targetId);
    if (targetNode) {
      void reactFlow.setCenter(targetNode.position.x + 112, targetNode.position.y + 42, {
        zoom: 1.05,
        duration: 250,
      });
    }
  }, [built.matchingNodeIds, nodes, onSelectNode, reactFlow]);

  const hasSearch = searchQuery.trim().length > 0;

  return (
    <div className="overflow-hidden rounded-lg border border-stone-200 bg-white shadow-xs">
      {/* Graph Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-stone-200 bg-stone-50/90 px-3.5 py-2.5">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          <div className="relative min-w-48 flex-1 sm:max-w-xs">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-stone-400" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  handleFocusMatch();
                }
              }}
              placeholder="Search ID, IP, MAC, or hostname..."
              aria-label="Search topology nodes"
              className="w-full rounded-md border border-stone-300 bg-white py-1.5 pr-3 pl-8 text-xs text-stone-900 placeholder:text-stone-400 focus:border-sky-600 focus:outline-none"
            />
          </div>

          {hasSearch && (
            <>
              <span
                data-testid="topology-search-count"
                className={`rounded border px-2 py-1 font-mono-tabular text-[11px] ${
                  built.matchingNodeIds.length > 0
                    ? 'border-amber-300 bg-amber-50 text-amber-800'
                    : 'border-stone-300 bg-white text-stone-500'
                }`}
              >
                {built.matchingNodeIds.length} match
                {built.matchingNodeIds.length === 1 ? '' : 'es'}
              </span>
              {built.matchingNodeIds.length > 0 && (
                <button
                  type="button"
                  onClick={handleFocusMatch}
                  className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-700 hover:bg-stone-100"
                >
                  <LocateFixed className="h-3.5 w-3.5" />
                  Focus
                </button>
              )}
              <button
                type="button"
                aria-label="Clear search"
                onClick={() => onSearchChange('')}
                className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-600 hover:bg-stone-100 hover:text-stone-900"
              >
                <X className="h-3.5 w-3.5" />
                Clear
              </button>
            </>
          )}
        </div>

        {/* Viewport & Status Filter Controls */}
        <div
          role="toolbar"
          aria-label="Topology graph controls"
          className="flex flex-wrap items-center gap-1.5"
        >
          <div
            role="group"
            aria-label="Topology status filter"
            className="mr-1 inline-flex items-center rounded border border-stone-300 bg-white p-0.5 text-[11px]"
          >
            {(['all', 'online', 'offline'] as const).map((status) => (
              <button
                key={status}
                type="button"
                aria-pressed={statusFilter === status}
                onClick={() => onStatusFilterChange(status)}
                className={`rounded px-2 py-1 font-medium capitalize transition-colors ${
                  statusFilter === status
                    ? 'bg-stone-900 text-white'
                    : 'text-stone-600 hover:text-stone-900'
                }`}
              >
                {status}
              </button>
            ))}
          </div>

          <button
            type="button"
            aria-label="Zoom in"
            title="Zoom in"
            onClick={handleZoomIn}
            className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-700 hover:bg-stone-100"
          >
            <ZoomIn className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Zoom In</span>
          </button>
          <button
            type="button"
            aria-label="Zoom out"
            title="Zoom out"
            onClick={handleZoomOut}
            className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-700 hover:bg-stone-100"
          >
            <ZoomOut className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Zoom Out</span>
          </button>
          <button
            type="button"
            aria-label="Fit graph to viewport"
            title="Fit view"
            onClick={handleFitView}
            className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-700 hover:bg-stone-100"
          >
            <Maximize2 className="h-3.5 w-3.5" />
            <span>Fit View</span>
          </button>
          <button
            type="button"
            aria-label="Reset graph view"
            title="Reset layout and viewport"
            onClick={handleResetView}
            className="inline-flex items-center gap-1 rounded border border-stone-300 bg-white px-2.5 py-1.5 text-xs text-stone-700 hover:bg-stone-100"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            <span>Reset</span>
          </button>
        </div>
      </div>

      {/* Interactive Canvas */}
      <div
        data-testid="topology-canvas-container"
        className="h-[460px] min-h-[420px] w-full sm:h-[540px] lg:h-[620px]"
      >
        <ReactFlow
          className="bg-[#f7f6f2]"
          nodes={nodes}
          edges={built.edges}
          nodeTypes={nodeTypes}
          edgeTypes={edgeTypes}
          onNodesChange={onNodesChange}
          onNodeDragStop={handleNodeDragStop}
          onNodeClick={(_event, node) => onSelectNode(node.id)}
          onPaneClick={() => onSelectNode(null)}
          fitView
          fitViewOptions={{ padding: 0.25 }}
          minZoom={0.2}
          maxZoom={2.5}
          nodesConnectable={false}
          elementsSelectable={true}
          onlyRenderVisibleElements={built.nodes.length > 60}
          proOptions={{ hideAttribution: true }}
        >
          <Background
            variant={BackgroundVariant.Dots}
            bgColor="#f7f6f2"
            gap={20}
            size={1}
            color="#d6d3d1"
          />
        </ReactFlow>
      </div>
    </div>
  );
}

export function TopologyCanvas(props: TopologyCanvasProps) {
  return (
    <ReactFlowProvider>
      <TopologyCanvasInner {...props} />
    </ReactFlowProvider>
  );
}
