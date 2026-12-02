import { AlertTriangle, Inbox, Loader2, RefreshCw } from 'lucide-react';

export function LoadingState({ message = 'Loading...' }: { message?: string }) {
  return (
    <div className="flex items-center justify-center gap-2.5 rounded-lg border border-stone-200 bg-white px-6 py-10 text-sm text-stone-600 shadow-xs">
      <Loader2 className="h-4 w-4 animate-spin text-stone-500" />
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
      className="flex flex-col gap-3 rounded-lg border border-rose-200 bg-rose-50/80 p-5 text-sm shadow-xs"
    >
      <div className="flex items-start gap-2.5 text-rose-800">
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-600" />
        <div>
          <p className="font-medium text-rose-900">{title}</p>
          <p className="mt-1 text-rose-700">{message}</p>
        </div>
      </div>
      {onRetry && (
        <div>
          <button
            type="button"
            onClick={onRetry}
            className="inline-flex items-center gap-1.5 rounded border border-rose-300 bg-white px-3 py-1.5 text-xs font-medium text-rose-800 hover:bg-rose-100"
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
    <div className="flex flex-col items-center justify-center rounded-lg border border-stone-200 bg-white px-6 py-12 text-center shadow-xs">
      <Inbox className="mb-3 h-7 w-7 text-stone-400" />
      <p className="text-sm font-medium text-stone-800">{title}</p>
      <p className="mt-1 max-w-md text-xs text-stone-500">{description}</p>
    </div>
  );
}
