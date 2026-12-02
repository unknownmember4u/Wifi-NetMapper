interface StatusBadgeProps {
  status: string;
  label?: string;
}

const STYLE_MAP: Record<string, string> = {
  online: 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30',
  connected: 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30',
  ok: 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30',
  up: 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30',
  offline: 'bg-rose-500/10 text-rose-400 border-rose-500/30',
  disconnected: 'bg-rose-500/10 text-rose-400 border-rose-500/30',
  down: 'bg-rose-500/10 text-rose-400 border-rose-500/30',
  reconnecting: 'bg-amber-500/10 text-amber-400 border-amber-500/30',
  connecting: 'bg-sky-500/10 text-sky-400 border-sky-500/30',
  unknown: 'bg-zinc-500/10 text-zinc-300 border-zinc-600/40',
};

export function StatusBadge({ status, label }: StatusBadgeProps) {
  const key = status.toLowerCase();
  const styles = STYLE_MAP[key] ?? STYLE_MAP.unknown;
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded border px-2 py-0.5 text-xs font-medium tracking-wide uppercase ${styles}`}
    >
      <span className="h-1.5 w-1.5 rounded-full bg-current" />
      {label ?? status}
    </span>
  );
}
