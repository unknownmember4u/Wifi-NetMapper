import { memo } from 'react';
import { Handle, Position, type NodeProps } from '@xyflow/react';
import { HelpCircle, Laptop, Monitor, Router } from 'lucide-react';
import { formatNodeKindLabel, type TopologyFlowNode } from './topologyGraph';

function getKindStyle(kind: string) {
  switch (kind) {
    case 'local_interface':
      return {
        border: 'border-sky-500/40 bg-sky-950/35',
        badge: 'border-sky-500/30 bg-sky-500/15 text-sky-300',
        iconWrap: 'bg-sky-500/15 text-sky-300',
        Icon: Laptop,
      };
    case 'gateway':
      return {
        border: 'border-emerald-500/40 bg-emerald-950/30',
        badge: 'border-emerald-500/30 bg-emerald-500/15 text-emerald-300',
        iconWrap: 'bg-emerald-500/15 text-emerald-300',
        Icon: Router,
      };
    case 'device':
      return {
        border: 'border-zinc-700/80 bg-zinc-900/90',
        badge: 'border-zinc-700 bg-zinc-800/90 text-zinc-300',
        iconWrap: 'bg-zinc-800 text-zinc-300',
        Icon: Monitor,
      };
    default:
      return {
        border: 'border-zinc-700/80 bg-zinc-900/90',
        badge: 'border-zinc-700 bg-zinc-800 text-zinc-300',
        iconWrap: 'bg-zinc-800 text-zinc-400',
        Icon: HelpCircle,
      };
  }
}

function getStatusDotClass(status: string | null): string | null {
  if (!status) {
    return null;
  }
  switch (status.toLowerCase()) {
    case 'online':
    case 'up':
      return 'bg-emerald-400';
    case 'offline':
    case 'down':
      return 'bg-rose-400';
    default:
      return 'bg-zinc-400';
  }
}

function TopologyNodeCardComponent({ data }: NodeProps<TopologyFlowNode>) {
  const { rawNode, title, subtitle, deviceStatus, selected, isSearchMatch, isDimmed } = data;
  const { border, badge, iconWrap, Icon } = getKindStyle(rawNode.kind);
  const statusDot = getStatusDotClass(deviceStatus);
  const kindLabel = formatNodeKindLabel(rawNode.kind);

  const ringClass = selected
    ? 'ring-2 ring-sky-400 border-sky-400 shadow-lg shadow-sky-500/20'
    : isSearchMatch
      ? 'ring-2 ring-amber-400 border-amber-400 shadow-lg shadow-amber-500/15'
      : border;

  return (
    <div
      data-testid={`topology-node-${rawNode.id}`}
      data-node-kind={rawNode.kind}
      data-selected={selected ? 'true' : 'false'}
      data-search-match={isSearchMatch ? 'true' : 'false'}
      className={`w-56 rounded-lg border px-3 py-2.5 text-left transition-all ${ringClass} ${
        isDimmed ? 'opacity-35' : 'opacity-100'
      }`}
    >
      <Handle
        type="target"
        position={Position.Top}
        isConnectable={false}
        className="!h-2 !w-2 !border-zinc-700 !bg-zinc-500"
      />

      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className={`inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${iconWrap}`}>
            <Icon className="h-4 w-4" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold text-zinc-100" title={title}>
              {title}
            </div>
            <div className="truncate font-mono-tabular text-[11px] text-zinc-400" title={subtitle}>
              {subtitle}
            </div>
          </div>
        </div>

        {statusDot && (
          <span
            title={`Status: ${deviceStatus}`}
            aria-label={`Status: ${deviceStatus}`}
            className={`mt-1 h-2 w-2 shrink-0 rounded-full ${statusDot}`}
          />
        )}
      </div>

      <div className="mt-2 flex items-center justify-between gap-2 text-[10px]">
        <span className={`rounded border px-1.5 py-0.5 font-medium uppercase tracking-wide ${badge}`}>
          {kindLabel}
        </span>
        {rawNode.vendor ? (
          <span className="truncate text-zinc-400" title={rawNode.vendor}>
            {rawNode.vendor}
          </span>
        ) : rawNode.interface ? (
          <span className="truncate font-mono-tabular text-zinc-500">{rawNode.interface}</span>
        ) : null}
      </div>

      <Handle
        type="source"
        position={Position.Bottom}
        isConnectable={false}
        className="!h-2 !w-2 !border-zinc-700 !bg-zinc-500"
      />
    </div>
  );
}

export const TopologyNodeCard = memo(TopologyNodeCardComponent);

