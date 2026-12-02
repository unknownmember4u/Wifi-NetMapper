export function TopologyLegend() {
  return (
    <div
      aria-label="Topology legend"
      data-testid="topology-legend"
      className="flex flex-wrap items-center gap-x-5 gap-y-2 rounded-lg border border-stone-200 bg-white px-3.5 py-2.5 text-[11px] text-stone-700 shadow-xs"
    >
      <span className="font-semibold text-stone-500 uppercase tracking-wider">Legend</span>

      <div className="flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-sky-400 bg-sky-100" />
          Local Interface
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-emerald-500 bg-emerald-100" />
          Gateway
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-stone-400 bg-white" />
          Device
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm ring-2 ring-amber-500" />
          Search Match
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm ring-2 ring-sky-600" />
          Selected
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block h-0.5 w-5 bg-emerald-600" />
          Observed (Default Gateway)
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block h-0.5 w-5 bg-sky-600" />
          Observed (L2 Reachability)
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block w-5 border-t-2 border-dashed border-amber-600" />
          Inferred
        </span>
      </div>
    </div>
  );
}

