import { AlertTriangle, Inbox, Loader2, RefreshCw } from 'lucide-react';

export function LoadingState({ message = 'Loading...' }: { message?: string }) {
  return (
    <div className="flex items-center justify-center gap-2.5 rounded-lg border border-zinc-800 bg-zinc-900/50 px-6 py-10 text-sm text-zinc-400">
      <Loader2 className="h-4 w-4 animate-spin text-zinc-400" />
      <span>{message}</span>
    </div>
  );
}

export function ErrorState({
  title = 'Unable to load data',
  message,
  onRetry,
}: {
  title?: string;
  message: string;
  onRetry?: () => void;
}) {
  return (
    <div
      role="alert"
      className="flex flex-col gap-3 rounded-lg border border-rose-500/30 bg-rose-950/20 p-5 text-sm"
    >
      <div className="flex items-start gap-2.5 text-rose-300">
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
        <div>
          <p className="font-medium text-rose-200">{title}</p>
          <p className="mt-1 text-rose-300/90">{message}</p>
        </div>
      </div>
      {onRetry && (
        <div>
          <button
            type="button"
            onClick={onRetry}
            className="inline-flex items-center gap-1.5 rounded border border-rose-500/40 bg-rose-500/10 px-3 py-1.5 text-xs font-medium text-rose-200 hover:bg-rose-500/20"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Retry
          </button>
        </div>
      )}
    </div>
  );
}

export function EmptyState({
  title,
  description,
}: {
  title: string;
  description: string;
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-lg border border-zinc-800 bg-zinc-900/40 px-6 py-12 text-center">
      <Inbox className="mb-3 h-7 w-7 text-zinc-500" />
      <p className="text-sm font-medium text-zinc-200">{title}</p>
      <p className="mt-1 max-w-md text-xs text-zinc-400">{description}</p>
    </div>
  );
}
