import { memo } from 'react';
import { BaseEdge, EdgeLabelRenderer, getBezierPath, type EdgeProps } from '@xyflow/react';
import type { TopologyFlowEdge } from './topologyGraph';

function buildCurvedPath(
  sourceX: number,
  sourceY: number,
  targetX: number,
  targetY: number,
  sourcePosition: EdgeProps['sourcePosition'],
  targetPosition: EdgeProps['targetPosition'],
  parallelIndex: number,
  parallelCount: number,
): [string, number, number] {
  if (parallelCount <= 1) {
    const [path, labelX, labelY] = getBezierPath({
      sourceX,
      sourceY,
      sourcePosition,
      targetX,
      targetY,
      targetPosition,
    });
    return [path, labelX, labelY];
  }

  // Spread parallel edges symmetrically horizontally/vertically so multiple
  // relationships (e.g. DefaultGateway + L2Reachability) stay distinct and legible.
  const offsetSlot = parallelIndex - (parallelCount - 1) / 2;
  const horizontalSpread = offsetSlot * 130;
  const verticalStagger = offsetSlot * 28;
  const midX = (sourceX + targetX) / 2 + horizontalSpread;
  const midY = (sourceY + targetY) / 2 + verticalStagger;
  const path = `M ${sourceX},${sourceY} Q ${midX},${midY} ${targetX},${targetY}`;
  const labelX = 0.25 * sourceX + 0.5 * midX + 0.25 * targetX;
  const labelY = 0.25 * sourceY + 0.5 * midY + 0.25 * targetY;
  return [path, labelX, labelY];
}

function TopologyEdgeViewComponent({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  markerEnd,
  style,
  data,
}: EdgeProps<TopologyFlowEdge>) {
  const parallelIndex = data?.parallelIndex ?? 0;
  const parallelCount = data?.parallelCount ?? 1;

  const [edgePath, labelX, labelY] = buildCurvedPath(
    sourceX,
    sourceY,
    targetX,
    targetY,
    sourcePosition,
    targetPosition,
    parallelIndex,
    parallelCount,
  );

  const label = data?.label ?? '';
  const confidencePercent = data?.confidencePercent ?? 0;
  const isObserved = data?.isObserved ?? true;
  const isHighlighted = data?.isHighlighted ?? false;
  const isDimmed = data?.isDimmed ?? false;
  const showLabel = data?.showLabel ?? true;
  const evidenceDetail = data?.rawEdge.evidence[0]?.detail;

  return (
    <>
      <BaseEdge id={id} path={edgePath} markerEnd={markerEnd} style={style} />
      {showLabel && (
        <EdgeLabelRenderer>
          <div
            data-testid={`topology-edge-label-${id}`}
            title={evidenceDetail ?? `${label} (${confidencePercent}%)`}
            style={{
              position: 'absolute',
              transform: `translate(-50%, -50%) translate(${labelX}px,${labelY}px)`,
              pointerEvents: 'none',
            }}
            className={`nodrag nopan rounded border px-1.5 py-0.5 font-mono-tabular text-[10px] leading-tight transition-opacity ${
              isDimmed ? 'opacity-25' : 'opacity-100'
            } ${
              isObserved
                ? isHighlighted
                  ? 'border-sky-400/60 bg-zinc-950/95 text-sky-200'
                  : 'border-zinc-700 bg-zinc-950/90 text-zinc-300'
                : 'border-amber-500/50 bg-amber-950/90 text-amber-200'
            }`}
          >
            {label} · {confidencePercent}%{!isObserved ? ' · Inferred' : ''}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
}

export const TopologyEdgeView = memo(TopologyEdgeViewComponent);

