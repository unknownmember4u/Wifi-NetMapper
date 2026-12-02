import { ArrowRight, ExternalLink, ShieldCheck, X } from 'lucide-react';
import { Link } from 'react-router-dom';
import { StatusBadge } from '../../components/common/StatusBadge';
import type { TopologyEdge, TopologyNode } from '../../types/api';
import { formatEdgeTypeLabel, formatNodeKindLabel } from './topologyGraph';

interface NodeInspectorPanelProps {
  node: TopologyNode;
  deviceStatus: string | null;
  statusLoading?: boolean;
  allEdges: TopologyEdge[];
  onClose: () => void;
  onSelectNode: (nodeId: string) => void;
}

function formatEvidenceTimestamp(timestampMs: number | null): string | null {
  if (timestampMs === null) {
    return null;
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  return date.toISOString().replace('T', ' ').slice(0, 19) + ' UTC';
}

export function NodeInspectorPanel({
  node,
  deviceStatus,
  statusLoading = false,
  allEdges,
  onClose,
  onSelectNode,
}: NodeInspectorPanelProps) {
  const relatedEdges = allEdges
    .filter((edge) => edge.source === node.id || edge.target === node.id)
    .sort((a, b) => a.id.localeCompare(b.id));

  const aggregatedEvidence = relatedEdges.flatMap((edge) =>
    edge.evidence.map((ev, index) => ({
      key: `${edge.id}-${index}`,
      edgeLabel: formatEdgeTypeLabel(edge.edge_type),
      source: ev.source,
      detail: ev.detail,
      timestamp: formatEvidenceTimestamp(ev.timestamp_ms),
    })),
  );

  return (
    <aside
      aria-label="Node inspection panel"
      data-testid="node-inspector-panel"
      className="flex flex-col rounded-lg border border-zinc-800 bg-zinc-900/70"
    >
      {/* Header */}
      <div className="flex items-start justify-between gap-3 border-b border-zinc-800 p-4">
        <div className="min-w-0">
          <div className="text-[11px] font-medium uppercase tracking-wider text-zinc-400">
            {formatNodeKindLabel(node.kind)}
          </div>
          <h2 className="mt-0.5 break-all font-mono-tabular text-sm font-semibold text-zinc-100">
            {node.id}
          </h2>
        </div>
        <button
          type="button"
          aria-label="Close node inspector"
          onClick={onClose}
          className="rounded border border-zinc-800 p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      {/* Attributes */}
      <div className="space-y-5 p-4 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-zinc-400">Status</span>
          {statusLoading && !deviceStatus ? (
            <span className="font-mono-tabular text-zinc-400">Loading...</span>
          ) : deviceStatus ? (
            <StatusBadge status={deviceStatus} />
          ) : (
            <span className="text-zinc-500">Not reported</span>
          )}
        </div>

        <dl className="space-y-3">
          <div>
            <dt className="text-zinc-400">Vendor</dt>
            <dd className="mt-0.5 text-zinc-200">{node.vendor ?? 'Unknown vendor'}</dd>
          </div>

          <div>
            <dt className="text-zinc-400">Interface</dt>
            <dd className="mt-0.5 font-mono-tabular text-zinc-200">
              {node.interface ?? 'Not reported'}
            </dd>
          </div>

          <div>
            <dt className="text-zinc-400">IP Addresses</dt>
            <dd className="mt-1">
              {node.ip_addresses.length > 0 ? (
                <ul className="space-y-1 font-mono-tabular text-zinc-200">
                  {node.ip_addresses.map((ip) => (
                    <li
                      key={ip}
                      className="break-all rounded border border-zinc-800 bg-zinc-950/90 px-2 py-1"
                    >
                      {ip}
                    </li>
                  ))}
                </ul>
              ) : (
                <span className="text-zinc-500">None reported</span>
              )}
            </dd>
          </div>

          <div>
            <dt className="text-zinc-400">MAC Addresses</dt>
            <dd className="mt-1">
              {node.mac_addresses.length > 0 ? (
                <ul className="space-y-1 font-mono-tabular text-zinc-200">
                  {node.mac_addresses.map((mac) => (
                    <li
                      key={mac}
                      className="break-all rounded border border-zinc-800 bg-zinc-950/90 px-2 py-1"
                    >
                      {mac}
                    </li>
                  ))}
                </ul>
              ) : (
                <span className="text-zinc-500">None reported</span>
              )}
            </dd>
          </div>

          <div>
            <dt className="text-zinc-400">Hostnames</dt>
            <dd className="mt-1">
              {node.hostnames.length > 0 ? (
                <ul className="space-y-1 font-mono-tabular text-zinc-200">
                  {node.hostnames.map((host) => (
                    <li
                      key={host}
                      className="break-all rounded border border-zinc-800 bg-zinc-950/90 px-2 py-1"
                    >
                      {host}
                    </li>
                  ))}
                </ul>
              ) : (
                <span className="text-zinc-500">None resolved</span>
              )}
            </dd>
          </div>
        </dl>

        {node.kind !== 'local_interface' && (
          <div>
            <Link
              to={`/devices/${encodeURIComponent(node.id)}`}
              className="inline-flex items-center gap-1.5 text-xs font-medium text-sky-400 hover:text-sky-300"
            >
              <span>Open device history</span>
              <ExternalLink className="h-3.5 w-3.5" />
            </Link>
          </div>
        )}

        {/* Related Edges */}
        <div className="border-t border-zinc-800 pt-4">
          <h3 className="mb-2.5 text-xs font-semibold text-zinc-200">
            Related Edges ({relatedEdges.length})
          </h3>
          {relatedEdges.length === 0 ? (
            <p className="text-zinc-500">No backend edges connect to this node.</p>
          ) : (
            <div className="space-y-2">
              {relatedEdges.map((edge) => {
                const isOutgoing = edge.source === node.id;
                const peerId = isOutgoing ? edge.target : edge.source;
                const pct = Math.round(edge.confidence.value * 100);
                const isObserved = edge.relation === 'observed';

                return (
                  <div
                    key={edge.id}
                    className="rounded border border-zinc-800 bg-zinc-950/80 p-2.5"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="font-medium text-zinc-200">
                        {formatEdgeTypeLabel(edge.edge_type)}
                      </span>
                      <span
                        className={`rounded border px-1.5 py-0.5 font-mono-tabular text-[10px] uppercase ${
                          isObserved
                            ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300'
                            : 'border-amber-500/30 bg-amber-500/10 text-amber-300'
                        }`}
                      >
                        {edge.relation} · {pct}% {edge.confidence.level}
                      </span>
                    </div>

                    <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px] text-zinc-400">
                      <span>{isOutgoing ? 'Outgoing to' : 'Incoming from'}</span>
                      <ArrowRight className="h-3 w-3 shrink-0 text-zinc-500" />
                      <button
                        type="button"
                        onClick={() => onSelectNode(peerId)}
                        className="break-all font-mono-tabular text-sky-400 hover:underline"
                      >
                        {peerId}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Associated Evidence */}
        <div className="border-t border-zinc-800 pt-4">
          <h3 className="mb-2.5 flex items-center gap-1.5 text-xs font-semibold text-zinc-200">
            <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
            <span>Associated Evidence ({aggregatedEvidence.length})</span>
          </h3>
          {aggregatedEvidence.length === 0 ? (
            <p className="text-zinc-500">No edge provenance evidence recorded for this node.</p>
          ) : (
            <div className="space-y-2">
              {aggregatedEvidence.map((item) => (
                <div
                  key={item.key}
                  className="rounded border border-zinc-800 bg-zinc-950/80 p-2.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-1 text-[11px]">
                    <span className="font-mono-tabular font-medium text-zinc-300">
                      [{item.source}]
                    </span>
                    <span className="text-zinc-500">{item.edgeLabel}</span>
                  </div>
                  <p className="mt-1 text-zinc-300">{item.detail}</p>
                  {item.timestamp && (
                    <div className="mt-1 font-mono-tabular text-[10px] text-zinc-500">
                      Observed: {item.timestamp}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </aside>
  );
}

