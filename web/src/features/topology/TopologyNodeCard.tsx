import { memo } from 'react';
import { Handle, Position, type NodeProps } from '@xyflow/react';
import { HelpCircle, Laptop, Monitor, Router } from 'lucide-react';
import { formatNodeKindLabel, type TopologyFlowNode } from './topologyGraph';

function getKindStyle(kind: string) {
  switch (kind) {
    case 'local_interface':
      return {
        border: 'border-sky-300 bg-sky-50/85 shadow-xs',
        badge: 'border-sky-200 bg-white text-sky-800',
        iconWrap: 'bg-sky-100 text-sky-700',
        Icon: Laptop,
      };
    case 'gateway':
      return {
        border: 'border-emerald-300 bg-emerald-50/85 shadow-xs',
        badge: 'border-emerald-200 bg-white text-emerald-800',
        iconWrap: 'bg-emerald-100 text-emerald-700',
        Icon: Router,
      };
    case 'device':
      return {
        border: 'border-stone-300 bg-white shadow-xs',
        badge: 'border-stone-200 bg-stone-100 text-stone-700',
        iconWrap: 'bg-stone-100 text-stone-700',
        Icon: Monitor,
      };
    default:
      return {
        border: 'border-stone-300 bg-white shadow-xs',
        badge: 'border-stone-200 bg-stone-100 text-stone-700',
        iconWrap: 'bg-stone-100 text-stone-500',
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
      return 'bg-emerald-600';
    case 'offline':
    case 'down':
      return 'bg-rose-600';
    default:
      return 'bg-stone-400';
  }
}

function TopologyNodeCardComponent({ data }: NodeProps<TopologyFlowNode>) {
  const { rawNode, title, subtitle, deviceStatus, selected, isSearchMatch, isDimmed } = data;
  const { border, badge, iconWrap, Icon } = getKindStyle(rawNode.kind);
  const statusDot = getStatusDotClass(deviceStatus);
  const kindLabel = formatNodeKindLabel(rawNode.kind);

  const ringClass = selected
    ? 'ring-2 ring-sky-600 border-sky-600 bg-white shadow-lg shadow-sky-900/10'
    : isSearchMatch
      ? 'ring-2 ring-amber-500 border-amber-500 bg-amber-50/60 shadow-md shadow-amber-900/10'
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
        className="!h-2 !w-2 !border-stone-400 !bg-white"
      />

      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className={`inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${iconWrap}`}>
            <Icon className="h-4 w-4" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <div className="truncate text-xs font-semibold text-stone-900" title={title}>
              {title}
            </div>
            <div className="truncate font-mono-tabular text-[11px] text-stone-500" title={subtitle}>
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
          <span className="truncate text-stone-600" title={rawNode.vendor}>
            {rawNode.vendor}
          </span>
        ) : rawNode.interface ? (
          <span className="truncate font-mono-tabular text-stone-500">{rawNode.interface}</span>
        ) : null}
      </div>

      <Handle
        type="source"
        position={Position.Bottom}
        isConnectable={false}
        className="!h-2 !w-2 !border-stone-400 !bg-white"
      />
    </div>
  );
}

export const TopologyNodeCard = memo(TopologyNodeCardComponent);

