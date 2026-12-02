export function TopologyLegend() {
  return (
    <div
      aria-label="Topology legend"
      data-testid="topology-legend"
      className="flex flex-wrap items-center gap-x-5 gap-y-2 rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5 text-[11px] text-zinc-300"
    >
      <span className="font-semibold text-zinc-400 uppercase tracking-wider">Legend</span>

      <div className="flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-sky-400 bg-sky-500/25" />
          Local Interface
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-emerald-400 bg-emerald-500/25" />
          Gateway
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm border border-zinc-500 bg-zinc-700/40" />
          Device
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm ring-2 ring-amber-400" />
          Search Match
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-2.5 w-2.5 rounded-sm ring-2 ring-sky-400" />
          Selected
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block h-0.5 w-5 bg-emerald-400" />
          Observed (Default Gateway)
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block h-0.5 w-5 bg-sky-400" />
          Observed (L2 Reachability)
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="inline-block w-5 border-t-2 border-dashed border-amber-400" />
          Inferred
        </span>
      </div>
    </div>
  );
}

