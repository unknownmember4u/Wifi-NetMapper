import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppProviders } from '../../../app/providers';
import { AppRoutes } from '../../../app/router';
import type { TopologyResponse } from '../../../types/api';
import {
  buildTopologyGraph,
  formatEdgeTypeLabel,
  formatNodeKindLabel,
  matchesNodeSearch,
} from '../topologyGraph';

function makeSampleTopology(): TopologyResponse {
  return {
    node_count: 3,
    edge_count: 3,
    network_context_available: true,
    nodes: {
      'interface:wlp2s0': {
        id: 'interface:wlp2s0',
        kind: 'local_interface',
        ip_addresses: ['192.168.1.50'],
        mac_addresses: ['90:0F:0C:1C:D0:7B'],
        hostnames: [],
        vendor: null,
        interface: 'wlp2s0',
      },
      'mac:00:11:22:33:44:01': {
        id: 'mac:00:11:22:33:44:01',
        kind: 'gateway',
        ip_addresses: ['192.168.1.1'],
        mac_addresses: ['00:11:22:33:44:01'],
        hostnames: ['gateway.lan'],
        vendor: 'MikroTik',
        interface: 'wlp2s0',
      },
      'mac:aa:bb:cc:dd:ee:02': {
        id: 'mac:aa:bb:cc:dd:ee:02',
        kind: 'device',
        ip_addresses: ['192.168.1.88'],
        mac_addresses: ['aa:bb:cc:dd:ee:02'],
        hostnames: ['nas.local'],
        vendor: 'Synology',
        interface: 'wlp2s0',
      },
    },
    edges: {
      'interface:wlp2s0->mac:00:11:22:33:44:01:defaultgateway': {
        id: 'interface:wlp2s0->mac:00:11:22:33:44:01:defaultgateway',
        source: 'interface:wlp2s0',
        target: 'mac:00:11:22:33:44:01',
        edge_type: 'default_gateway',
        relation: 'observed',
        confidence: { value: 1.0, level: 'confirmed' },
        evidence: [
          {
            source: 'kernel_routing_table',
            detail: 'Active IPv4 default route via 192.168.1.1 on dev wlp2s0',
            timestamp_ms: 1700000000000,
          },
        ],
      },
      'interface:wlp2s0->mac:00:11:22:33:44:01:l2reachability': {
        id: 'interface:wlp2s0->mac:00:11:22:33:44:01:l2reachability',
        source: 'interface:wlp2s0',
        target: 'mac:00:11:22:33:44:01',
        edge_type: 'l2_reachability',
        relation: 'observed',
        confidence: { value: 1.0, level: 'confirmed' },
        evidence: [
          {
            source: 'l2_reachability',
            detail: 'Gateway answered ARP probe on wlp2s0',
            timestamp_ms: null,
          },
        ],
      },
      'mac:00:11:22:33:44:01->mac:aa:bb:cc:dd:ee:02:inferred': {
        id: 'mac:00:11:22:33:44:01->mac:aa:bb:cc:dd:ee:02:inferred',
        source: 'mac:00:11:22:33:44:01',
        target: 'mac:aa:bb:cc:dd:ee:02',
        edge_type: 'l2_reachability',
        relation: 'inferred',
        confidence: { value: 0.72, level: 'inferred' },
        evidence: [
          {
            source: 'passive_timing',
            detail: 'Secondary reachability hint with incomplete ARP state',
            timestamp_ms: null,
          },
        ],
      },
    },
  };
}

function renderTopologyRoute() {
  return render(
    <AppProviders>
      <MemoryRouter initialEntries={['/topology']}>
        <AppRoutes />
      </MemoryRouter>
    </AppProviders>,
  );
}

describe('topologyGraph pure transformation & layout', () => {
  it('converts all node kinds, observed vs inferred edges, and separates parallel edges', () => {
    const sample = makeSampleTopology();
    const statusMap = new Map([
      ['mac:00:11:22:33:44:01', 'online'],
      ['mac:aa:bb:cc:dd:ee:02', 'offline'],
    ]);

    const built = buildTopologyGraph(sample, {
      selectedNodeId: 'mac:00:11:22:33:44:01',
      deviceStatusById: statusMap,
      localInterfaceState: 'up',
    });

    expect(built.nodes).toHaveLength(3);
    expect(built.edges).toHaveLength(3);

    const localNode = built.nodes.find((n) => n.id === 'interface:wlp2s0');
    const gwNode = built.nodes.find((n) => n.id === 'mac:00:11:22:33:44:01');
    const devNode = built.nodes.find((n) => n.id === 'mac:aa:bb:cc:dd:ee:02');

    expect(localNode?.data.deviceStatus).toBe('up');
    expect(gwNode?.data.selected).toBe(true);
    expect(gwNode?.data.deviceStatus).toBe('online');
    expect(devNode?.data.deviceStatus).toBe('offline');
    // Tier hierarchy places local_interface above gateway above devices
    expect(localNode!.position.y).toBeLessThan(gwNode!.position.y);
    expect(gwNode!.position.y).toBeLessThan(devNode!.position.y);

    // Parallel edges between local interface and gateway receive distinct indices
    const gwEdges = built.edges.filter(
      (e) => e.source === 'interface:wlp2s0' && e.target === 'mac:00:11:22:33:44:01',
    );
    expect(gwEdges).toHaveLength(2);
    expect(gwEdges.map((e) => e.data?.parallelIndex).sort()).toEqual([0, 1]);
    expect(gwEdges.every((e) => e.data?.parallelCount === 2)).toBe(true);
    expect(gwEdges.every((e) => e.style?.strokeDasharray === undefined)).toBe(true);

    // Inferred edge uses dashed style and inferred label metadata
    const inferredEdge = built.edges.find(
      (e) => e.id === 'mac:00:11:22:33:44:01->mac:aa:bb:cc:dd:ee:02:inferred',
    );
    expect(inferredEdge?.data?.isObserved).toBe(false);
    expect(inferredEdge?.data?.confidencePercent).toBe(72);
    expect(inferredEdge?.style?.strokeDasharray).toBe('6 4');
  });

  it('matches search by ID, IP, MAC, and hostname without fabricating nodes', () => {
    const sample = makeSampleTopology();
    const nas = sample.nodes['mac:aa:bb:cc:dd:ee:02'];

    expect(matchesNodeSearch(nas, 'aa:bb:cc:dd:ee:02')).toBe(true);
    expect(matchesNodeSearch(nas, '192.168.1.88')).toBe(true);
    expect(matchesNodeSearch(nas, 'NAS.LOCAL')).toBe(true);
    expect(matchesNodeSearch(nas, 'BB:CC:DD')).toBe(true);
    expect(matchesNodeSearch(nas, 'nonexistent')).toBe(false);

    const built = buildTopologyGraph(sample, { searchQuery: 'nas.local' });
    expect(built.matchingNodeIds).toEqual(['mac:aa:bb:cc:dd:ee:02']);
    expect(built.nodes.find((n) => n.id === 'mac:aa:bb:cc:dd:ee:02')?.data.isSearchMatch).toBe(true);
    expect(built.nodes.find((n) => n.id === 'interface:wlp2s0')?.data.isDimmed).toBe(true);
  });

  it('handles missing optional metadata and large non-overlapping topologies cleanly', () => {
    const nodes: TopologyResponse['nodes'] = {};
    for (let i = 0; i < 75; i++) {
      const id = `ip:10.0.0.${i + 1}`;
      nodes[id] = {
        id,
        kind: 'device',
        ip_addresses: [],
        mac_addresses: [],
        hostnames: [],
        vendor: null,
        interface: null,
      };
    }

    const built = buildTopologyGraph({
      nodes,
      edges: {},
      node_count: 75,
      edge_count: 0,
      network_context_available: false,
    });

    expect(built.nodes).toHaveLength(75);
    const coords = new Set(built.nodes.map((n) => `${n.position.x},${n.position.y}`));
    expect(coords.size).toBe(75);
    expect(formatNodeKindLabel('local_interface')).toBe('Local Interface');
    expect(formatEdgeTypeLabel('default_gateway')).toBe('Default Gateway');
  });
});

describe('TopologyPage interactive UI', () => {
  const socketRef: {
    current: {
      onopen: ((ev: Event) => void) | null;
      onmessage: ((ev: MessageEvent) => void) | null;
      close: () => void;
    } | null;
  } = { current: null };

  beforeEach(() => {
    window.localStorage.clear();
    socketRef.current = null;

    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      width: 800,
      height: 600,
      top: 0,
      right: 800,
      bottom: 600,
      left: 0,
      toJSON: () => ({}),
    });

    class StubWebSocket {
      onopen: ((ev: Event) => void) | null = null;
      onmessage: ((ev: MessageEvent) => void) | null = null;
      onerror: ((ev: Event) => void) | null = null;
      onclose: ((ev: CloseEvent) => void) | null = null;
      constructor() {
        socketRef.current = this;
        setTimeout(() => this.onopen?.(new Event('open')), 0);
      }
      close() {}
    }
    vi.stubGlobal('WebSocket', StubWebSocket);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders interactive nodes, controls, legend, search highlight, and inspector without auto-scanning', async () => {
    const sample = makeSampleTopology();
    // Include one minimal-metadata device to test fallback text in inspector
    sample.nodes['ip:192.168.1.99'] = {
      id: 'ip:192.168.1.99',
      kind: 'device',
      ip_addresses: [],
      mac_addresses: [],
      hostnames: [],
      vendor: null,
      interface: null,
    };
    sample.node_count = 4;

    let scanCalls = 0;

    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        if (url.endsWith('/api/scan') && method === 'POST') {
          scanCalls += 1;
        }
        if (url.endsWith('/api/health')) {
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
              status: 200,
            }),
          );
        }
        if (url.endsWith('/api/network')) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                interface: {
                  name: 'wlp2s0',
                  index: 3,
                  mac: '90:0F:0C:1C:D0:7B',
                  state: 'up',
                  ipv4: ['192.168.1.50/24'],
                  ipv6: [],
                },
                address: '192.168.1.50/24',
                subnet: '192.168.1.0/24',
                gateway: '192.168.1.1',
              }),
              { status: 200 },
            ),
          );
        }
        if (url.includes('/api/devices/')) {
          return Promise.resolve(new Response('{"error":{"code":"not_found","message":"Missing"}}', { status: 404 }));
        }
        if (url.includes('/api/devices')) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                devices: [
                  {
                    id: 'mac:00:11:22:33:44:01',
                    vendor: 'MikroTik',
                    hostnames: ['gateway.lan'],
                    status: 'online',
                    first_seen_ms: 1700000000000,
                    last_seen_ms: 1700000005000,
                    first_seen_utc: '2023-11-14 22:13:20 UTC',
                    last_seen_utc: '2023-11-14 22:13:25 UTC',
                    addresses: [],
                    services: [
                      {
                        protocol: 'tcp',
                        port: 22,
                        name: 'ssh',
                        first_seen_ms: 1700000000000,
                        last_seen_ms: 1700000005000,
                        first_seen_utc: '2023-11-14 22:13:20 UTC',
                        last_seen_utc: '2023-11-14 22:13:25 UTC',
                      },
                      {
                        protocol: 'tcp',
                        port: 80,
                        name: 'http',
                        first_seen_ms: 1700000000000,
                        last_seen_ms: 1700000005000,
                        first_seen_utc: '2023-11-14 22:13:20 UTC',
                        last_seen_utc: '2023-11-14 22:13:25 UTC',
                      },
                    ],
                  },
                  {
                    id: 'mac:aa:bb:cc:dd:ee:02',
                    vendor: 'Synology',
                    hostnames: ['nas.local'],
                    status: 'offline',
                    first_seen_ms: 1700000000000,
                    last_seen_ms: 1700000001000,
                    first_seen_utc: '2023-11-14 22:13:20 UTC',
                    last_seen_utc: '2023-11-14 22:13:21 UTC',
                    addresses: [],
                  },
                ],
                pagination: { limit: 200, offset: 0, total: 2 },
              }),
              { status: 200 },
            ),
          );
        }
        if (url.endsWith('/api/topology')) {
          return Promise.resolve(new Response(JSON.stringify(sample), { status: 200 }));
        }
        return Promise.resolve(new Response('{}', { status: 404 }));
      }),
    );

    const user = userEvent.setup();
    renderTopologyRoute();

    await waitFor(() => {
      expect(screen.getByTestId('topology-legend')).toBeInTheDocument();
      expect(screen.getByTestId('topology-node-interface:wlp2s0')).toBeInTheDocument();
      expect(screen.getByTestId('topology-node-mac:00:11:22:33:44:01')).toBeInTheDocument();
      expect(screen.getByTestId('topology-node-mac:aa:bb:cc:dd:ee:02')).toBeInTheDocument();
    });
    expect(scanCalls).toBe(0);

    // Search by hostname -> highlights matching node and clears cleanly
    const searchInput = screen.getByLabelText('Search topology nodes');
    await user.type(searchInput, 'nas.local');
    expect(screen.getByTestId('topology-search-count')).toHaveTextContent('1 match');
    expect(screen.getByTestId('topology-node-mac:aa:bb:cc:dd:ee:02')).toHaveAttribute(
      'data-search-match',
      'true',
    );
    await user.click(screen.getByRole('button', { name: /Clear search/i }));
    expect(screen.queryByTestId('topology-search-count')).not.toBeInTheDocument();

    // Select Gateway node -> inspector opens with evidence, services & related edges
    fireEvent.click(screen.getByTestId('topology-node-mac:00:11:22:33:44:01'));
    const inspector = await screen.findByTestId('node-inspector-panel');
    expect(inspector).toHaveTextContent('mac:00:11:22:33:44:01');
    expect(inspector).toHaveTextContent('MikroTik');
    expect(inspector).toHaveTextContent('192.168.1.1');
    expect(inspector).toHaveTextContent('Discovered Services (2)');
    expect(inspector).toHaveTextContent('tcp/22 · ssh');
    expect(inspector).toHaveTextContent('tcp/80 · http');
    expect(inspector).toHaveTextContent('Related Edges (3)');
    expect(inspector).toHaveTextContent('Active IPv4 default route via 192.168.1.1 on dev wlp2s0');
    expect(inspector).toHaveTextContent('inferred · 72% inferred');

    // Close inspector
    await user.click(screen.getByRole('button', { name: /Close node inspector/i }));
    expect(screen.queryByTestId('node-inspector-panel')).not.toBeInTheDocument();

    // Select sparse-metadata node -> clean fallback text for missing fields
    fireEvent.click(screen.getByTestId('topology-node-ip:192.168.1.99'));
    const sparseInspector = await screen.findByTestId('node-inspector-panel');
    expect(sparseInspector).toHaveTextContent('ip:192.168.1.99');
    expect(sparseInspector).toHaveTextContent('Unknown vendor');
    expect(sparseInspector).toHaveTextContent('None reported');
    expect(sparseInspector).toHaveTextContent('None resolved');
    expect(sparseInspector).toHaveTextContent('Not reported');

    // Close inspector again
    await user.click(screen.getByRole('button', { name: /Close node inspector/i }));
    expect(screen.queryByTestId('node-inspector-panel')).not.toBeInTheDocument();

    // Status filter hides non-matching remote nodes while preserving local interface context
    await user.click(screen.getByRole('button', { name: 'offline' }));
    await waitFor(() => {
      expect(screen.queryByTestId('topology-node-mac:00:11:22:33:44:01')).not.toBeInTheDocument();
      expect(screen.getByTestId('topology-node-mac:aa:bb:cc:dd:ee:02')).toBeInTheDocument();
      expect(screen.getByTestId('topology-node-interface:wlp2s0')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'all' }));
    await waitFor(() => {
      expect(screen.getByTestId('topology-node-mac:00:11:22:33:44:01')).toBeInTheDocument();
    });

    // Export JSON creates downloadable object URL safely
    const createUrlSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:mock-topology');
    const revokeUrlSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    await user.click(screen.getByRole('button', { name: /Export JSON/i }));
    expect(createUrlSpy).toHaveBeenCalledTimes(1);
    expect(revokeUrlSpy).toHaveBeenCalledWith('blob:mock-topology');

    // Graph controls are interactive and safe
    await user.click(screen.getByRole('button', { name: /Zoom in/i }));
    await user.click(screen.getByRole('button', { name: /Zoom out/i }));
    await user.click(screen.getByRole('button', { name: /Fit graph to viewport/i }));
    await user.click(screen.getByRole('button', { name: /Reset graph view/i }));

    // WebSocket event invalidates topology and renders newly added node
    sample.nodes['mac:aa:bb:cc:dd:ee:03'] = {
      id: 'mac:aa:bb:cc:dd:ee:03',
      kind: 'device',
      ip_addresses: ['192.168.1.120'],
      mac_addresses: ['aa:bb:cc:dd:ee:03'],
      hostnames: ['printer.lan'],
      vendor: 'Brother',
      interface: 'wlp2s0',
    };
    sample.node_count = 5;

    act(() => {
      socketRef.current?.onmessage?.(
        new MessageEvent('message', {
          data: JSON.stringify({
            event_type: 'device_first_observed',
            device_id: 'mac:aa:bb:cc:dd:ee:03',
            timestamp: 1700000010000,
            timestamp_utc: '2023-11-14 22:13:30 UTC',
            metadata: {},
          }),
        }),
      );
    });

    await waitFor(() => {
      expect(screen.getByTestId('topology-node-mac:aa:bb:cc:dd:ee:03')).toBeInTheDocument();
    });
  }, 15_000);

  it('handles empty topology and API failure error states cleanly', async () => {
    let failTopology = true;

    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        if (url.endsWith('/api/health')) {
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', version: '0.1.0', database: 'ok' }), {
              status: 200,
            }),
          );
        }
        if (url.endsWith('/api/network')) {
          return Promise.resolve(new Response('{"error":{"code":"network_unavailable","message":"None"}}', { status: 503 }));
        }
        if (url.includes('/api/devices')) {
          return Promise.resolve(
            new Response(
              JSON.stringify({ devices: [], pagination: { limit: 200, offset: 0, total: 0 } }),
              { status: 200 },
            ),
          );
        }
        if (url.endsWith('/api/topology')) {
          if (failTopology) {
            return Promise.resolve(
              new Response(
                JSON.stringify({ error: { code: 'internal_error', message: 'Topology DB unavailable' } }),
                { status: 500 },
              ),
            );
          }
          return Promise.resolve(
            new Response(
              JSON.stringify({
                nodes: {},
                edges: {},
                node_count: 0,
                edge_count: 0,
                network_context_available: false,
              }),
              { status: 200 },
            ),
          );
        }
        return Promise.resolve(new Response('{}', { status: 404 }));
      }),
    );

    const user = userEvent.setup();
    renderTopologyRoute();

    await waitFor(
      () => {
        expect(screen.getByText('Unable to load topology')).toBeInTheDocument();
        expect(screen.getByText('Topology DB unavailable')).toBeInTheDocument();
      },
      { timeout: 3000 },
    );

    failTopology = false;
    await user.click(screen.getByRole('button', { name: /Retry/i }));

    await waitFor(() => {
      expect(screen.getByText('No topology nodes available')).toBeInTheDocument();
    });
  });
});
