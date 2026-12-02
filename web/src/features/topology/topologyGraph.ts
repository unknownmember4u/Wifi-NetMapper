import { MarkerType, type Edge, type Node } from '@xyflow/react';
import type { TopologyEdge, TopologyNode, TopologyResponse } from '../../types/api';

export interface TopologyGraphNodeData extends Record<string, unknown> {
  rawNode: TopologyNode;
  title: string;
  subtitle: string;
  deviceStatus: string | null;
  selected: boolean;
  isSearchMatch: boolean;
  isDimmed: boolean;
}

export interface TopologyGraphEdgeData extends Record<string, unknown> {
  rawEdge: TopologyEdge;
  label: string;
  confidencePercent: number;
  isObserved: boolean;
  isHighlighted: boolean;
  isDimmed: boolean;
  showLabel: boolean;
  parallelIndex: number;
  parallelCount: number;
}

export type TopologyFlowNode = Node<TopologyGraphNodeData, 'topologyNode'>;
export type TopologyFlowEdge = Edge<TopologyGraphEdgeData, 'topologyEdge'>;

export type TopologyStatusFilter = 'all' | 'online' | 'offline';

export interface BuildTopologyGraphOptions {
  selectedNodeId?: string | null;
  searchQuery?: string;
  statusFilter?: TopologyStatusFilter;
  deviceStatusById?: ReadonlyMap<string, string>;
  localInterfaceState?: string | null;
  positionOverrides?: ReadonlyMap<string, { x: number; y: number }>;
}

export interface BuiltTopologyGraph {
  nodes: TopologyFlowNode[];
  edges: TopologyFlowEdge[];
  matchingNodeIds: string[];
}

const NODE_COL_GAP = 270;
const NODE_ROW_GAP = 175;
const TIER_GAP = 220;
const GATEWAY_CENTER_CORRIDOR_HALF = 280;
const LARGE_TOPOLOGY_EDGE_THRESHOLD = 40;

export function formatNodeKindLabel(kind: string): string {
  switch (kind) {
    case 'local_interface':
      return 'Local Interface';
    case 'gateway':
      return 'Gateway';
    case 'device':
      return 'Device';
    default:
      return kind
        .split('_')
        .filter(Boolean)
        .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
        .join(' ');
  }
}

export function formatEdgeTypeLabel(edgeType: string): string {
  switch (edgeType) {
    case 'default_gateway':
      return 'Default Gateway';
    case 'l2_reachability':
      return 'L2 Reachability';
    default:
      return edgeType
        .split('_')
        .filter(Boolean)
        .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
        .join(' ');
  }
}

export function matchesNodeSearch(node: TopologyNode, rawQuery: string): boolean {
  const query = rawQuery.trim().toLowerCase();
  if (!query) {
    return false;
  }

  if (node.id.toLowerCase().includes(query)) {
    return true;
  }
  if (node.ip_addresses.some((ip) => ip.toLowerCase().includes(query))) {
    return true;
  }
  if (node.mac_addresses.some((mac) => mac.toLowerCase().includes(query))) {
    return true;
  }
  if (node.hostnames.some((hostname) => hostname.toLowerCase().includes(query))) {
    return true;
  }
  return false;
}

function getPrimaryNodeTitle(node: TopologyNode): string {
  if (node.kind === 'local_interface') {
    return node.interface ?? node.id;
  }
  if (node.hostnames.length > 0) {
    return node.hostnames[0];
  }
  if (node.ip_addresses.length > 0) {
    return node.ip_addresses[0];
  }
  return node.id;
}

function getNodeSubtitle(node: TopologyNode): string {
  if (node.ip_addresses.length > 0) {
    return node.ip_addresses[0];
  }
  if (node.mac_addresses.length > 0) {
    return node.mac_addresses[0];
  }
  if (node.vendor) {
    return node.vendor;
  }
  return node.id;
}

function getEdgeStrokeColor(edge: TopologyEdge, isHighlighted: boolean): string {
  if (edge.relation !== 'observed') {
    return isHighlighted ? '#b45309' : '#d97706';
  }
  if (edge.edge_type === 'default_gateway') {
    return isHighlighted ? '#047857' : '#059669';
  }
  return isHighlighted ? '#0369a1' : '#0284c7';
}

function pairKey(source: string, target: string): string {
  return source <= target ? `${source}::${target}` : `${target}::${source}`;
}

function computeTierPositions(nodes: TopologyNode[]): Map<string, { x: number; y: number }> {
  const positions = new Map<string, { x: number; y: number }>();

  const localNodes = nodes
    .filter((n) => n.kind === 'local_interface')
    .sort((a, b) => a.id.localeCompare(b.id));
  const gatewayNodes = nodes
    .filter((n) => n.kind === 'gateway')
    .sort((a, b) => a.id.localeCompare(b.id));
  const deviceNodes = nodes
    .filter((n) => n.kind !== 'local_interface' && n.kind !== 'gateway')
    .sort((a, b) => a.id.localeCompare(b.id));

  let currentY = 0;

  if (localNodes.length > 0) {
    const startX = -((localNodes.length - 1) * NODE_COL_GAP) / 2;
    localNodes.forEach((node, idx) => {
      positions.set(node.id, { x: startX + idx * NODE_COL_GAP, y: currentY });
    });
    currentY += TIER_GAP;
  }

  // For a clean 3-node topology (local + gateway + 1 device), fan gateway left and device right
  // so no LocalInterface->Device edge ever passes behind the Gateway card.
  if (gatewayNodes.length === 1 && deviceNodes.length === 1 && localNodes.length > 0) {
    positions.set(gatewayNodes[0].id, { x: -220, y: currentY });
    positions.set(deviceNodes[0].id, { x: 220, y: currentY + 60 });
    return positions;
  }

  if (gatewayNodes.length > 0) {
    const startX = -((gatewayNodes.length - 1) * NODE_COL_GAP) / 2;
    gatewayNodes.forEach((node, idx) => {
      positions.set(node.id, { x: startX + idx * NODE_COL_GAP, y: currentY });
    });
    currentY += TIER_GAP;
  }

  if (deviceNodes.length > 0) {
    if (gatewayNodes.length === 1) {
      // Split devices symmetrically around the central gateway vertical corridor so skip-tier edges
      // from LocalInterface clear the Gateway card cleanly.
      const halfCols = Math.min(3, Math.max(1, Math.ceil(Math.sqrt(deviceNodes.length / 2))));
      const rowCapacity = halfCols * 2;
      deviceNodes.forEach((node, idx) => {
        const row = Math.floor(idx / rowCapacity);
        const slot = idx % rowCapacity;
        const side = slot % 2 === 0 ? -1 : 1;
        const stepOut = Math.floor(slot / 2);
        positions.set(node.id, {
          x: side * (GATEWAY_CENTER_CORRIDOR_HALF + stepOut * NODE_COL_GAP),
          y: currentY + row * NODE_ROW_GAP,
        });
      });
    } else {
      const cols = Math.min(6, Math.max(1, Math.ceil(Math.sqrt(deviceNodes.length))));
      deviceNodes.forEach((node, idx) => {
        const row = Math.floor(idx / cols);
        const col = idx % cols;
        const itemsInRow = Math.min(cols, deviceNodes.length - row * cols);
        const rowStartX = -((itemsInRow - 1) * NODE_COL_GAP) / 2;
        positions.set(node.id, {
          x: rowStartX + col * NODE_COL_GAP,
          y: currentY + row * NODE_ROW_GAP,
        });
      });
    }
  }

  return positions;
}

export function buildTopologyGraph(
  topology: TopologyResponse,
  options: BuildTopologyGraphOptions = {},
): BuiltTopologyGraph {
  const {
    selectedNodeId = null,
    searchQuery = '',
    statusFilter = 'all',
    deviceStatusById,
    localInterfaceState = null,
    positionOverrides,
  } = options;

  const rawNodes = Object.values(topology.nodes).filter((node) => {
    if (statusFilter === 'all' || node.kind === 'local_interface') {
      return true;
    }
    const status = deviceStatusById?.get(node.id)?.toLowerCase();
    return status === statusFilter;
  });
  const visibleNodeIds = new Set(rawNodes.map((n) => n.id));
  const rawEdges = Object.values(topology.edges)
    .filter((edge) => visibleNodeIds.has(edge.source) && visibleNodeIds.has(edge.target))
    .sort((a, b) => a.id.localeCompare(b.id));

  const trimmedQuery = searchQuery.trim();
  const hasActiveSearch = trimmedQuery.length > 0;
  const matchingSet = new Set<string>();

  for (const node of rawNodes) {
    if (hasActiveSearch && matchesNodeSearch(node, trimmedQuery)) {
      matchingSet.add(node.id);
    }
  }

  const basePositions = computeTierPositions(rawNodes);

  const flowNodes: TopologyFlowNode[] = rawNodes
    .slice()
    .sort((a, b) => a.id.localeCompare(b.id))
    .map((node) => {
      const isSelected = selectedNodeId === node.id;
      const isSearchMatch = matchingSet.has(node.id);
      const isDimmed = hasActiveSearch && !isSearchMatch && !isSelected;
      const pos = positionOverrides?.get(node.id) ?? basePositions.get(node.id) ?? { x: 0, y: 0 };

      const deviceStatus =
        node.kind === 'local_interface'
          ? localInterfaceState
          : (deviceStatusById?.get(node.id) ?? null);

      return {
        id: node.id,
        type: 'topologyNode',
        position: pos,
        selected: isSelected,
        zIndex: isSelected ? 30 : isSearchMatch ? 20 : 10,
        data: {
          rawNode: node,
          title: getPrimaryNodeTitle(node),
          subtitle: getNodeSubtitle(node),
          deviceStatus,
          selected: isSelected,
          isSearchMatch,
          isDimmed,
        },
      };
    });

  // Group parallel edges between the same node pair so curves and labels do not overlap.
  const groupedEdges = new Map<string, TopologyEdge[]>();
  for (const edge of rawEdges) {
    const key = pairKey(edge.source, edge.target);
    const group = groupedEdges.get(key);
    if (group) {
      group.push(edge);
    } else {
      groupedEdges.set(key, [edge]);
    }
  }

  const denseGraph = rawEdges.length > LARGE_TOPOLOGY_EDGE_THRESHOLD;

  const flowEdges: TopologyFlowEdge[] = [];
  for (const edge of rawEdges) {
    const group = groupedEdges.get(pairKey(edge.source, edge.target)) ?? [edge];
    const parallelIndex = group.findIndex((item) => item.id === edge.id);
    const parallelCount = group.length;
    const isObserved = edge.relation === 'observed';
    const connectedToFocus =
      (selectedNodeId !== null && (edge.source === selectedNodeId || edge.target === selectedNodeId)) ||
      matchingSet.has(edge.source) ||
      matchingSet.has(edge.target);

    const isHighlighted = connectedToFocus;
    const isDimmed =
      (hasActiveSearch && !matchingSet.has(edge.source) && !matchingSet.has(edge.target)) ||
      (selectedNodeId !== null && !connectedToFocus);

    const stroke = getEdgeStrokeColor(edge, isHighlighted);
    const confidencePercent = Math.round(edge.confidence.value * 100);
    const showLabel =
      !denseGraph ||
      connectedToFocus ||
      edge.edge_type === 'default_gateway' ||
      edge.relation !== 'observed';

    flowEdges.push({
      id: edge.id,
      source: edge.source,
      target: edge.target,
      type: 'topologyEdge',
      zIndex: isHighlighted ? 15 : 5,
      markerEnd: {
        type: MarkerType.ArrowClosed,
        color: stroke,
        width: 16,
        height: 16,
      },
      style: {
        stroke,
        strokeWidth: isHighlighted ? 2.4 : edge.edge_type === 'default_gateway' ? 2.1 : 1.6,
        strokeDasharray: isObserved ? undefined : '6 4',
        opacity: isDimmed ? 0.25 : 0.95,
      },
      data: {
        rawEdge: edge,
        label: formatEdgeTypeLabel(edge.edge_type),
        confidencePercent,
        isObserved,
        isHighlighted,
        isDimmed,
        showLabel,
        parallelIndex: Math.max(0, parallelIndex),
        parallelCount,
      },
    });
  }

  return {
    nodes: flowNodes,
    edges: flowEdges,
    matchingNodeIds: Array.from(matchingSet).sort((a, b) => a.localeCompare(b)),
  };
}

