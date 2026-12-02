interface StatusBadgeProps {
  status: string;
  label?: string;
}

const STYLE_MAP: Record<string, string> = {
  online: 'bg-emerald-50 text-emerald-800 border-emerald-200',
  connected: 'bg-emerald-50 text-emerald-800 border-emerald-200',
  ok: 'bg-emerald-50 text-emerald-800 border-emerald-200',
  up: 'bg-emerald-50 text-emerald-800 border-emerald-200',
  offline: 'bg-rose-50 text-rose-800 border-rose-200',
  disconnected: 'bg-rose-50 text-rose-800 border-rose-200',
  down: 'bg-rose-50 text-rose-800 border-rose-200',
  reconnecting: 'bg-amber-50 text-amber-800 border-amber-200',
  connecting: 'bg-sky-50 text-sky-800 border-sky-200',
  unknown: 'bg-stone-100 text-stone-700 border-stone-300',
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
