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
            className={`nodrag nopan rounded border px-1.5 py-0.5 font-mono-tabular text-[10px] leading-tight shadow-xs transition-opacity ${
              isDimmed ? 'opacity-25' : 'opacity-100'
            } ${
              isObserved
                ? isHighlighted
                  ? 'border-sky-300 bg-white text-sky-900'
                  : 'border-stone-300 bg-white/95 text-stone-700'
                : 'border-amber-300 bg-amber-50/95 text-amber-900'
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

