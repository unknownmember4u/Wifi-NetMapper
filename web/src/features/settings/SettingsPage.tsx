import { useState } from 'react';
import { useApiSettings, useLiveEvents } from '../../app/providers';
import { StatusBadge } from '../../components/common/StatusBadge';
import { ApiClientError, DEFAULT_API_BASE_URL } from '../../lib/api-client';

export function SettingsPage() {
  const { apiBaseUrl, setApiBaseUrl, resetApiBaseUrl } = useApiSettings();
  const { status: wsStatus, reconnectAttempts, reconnect } = useLiveEvents();

  const [draftUrl, setDraftUrl] = useState(apiBaseUrl);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [savedMsg, setSavedMsg] = useState<string | null>(null);

  const handleSave = (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSavedMsg(null);
    try {
      setApiBaseUrl(draftUrl);
      setSavedMsg('API base URL updated.');
    } catch (err) {
      setErrorMsg(err instanceof ApiClientError ? err.message : 'Invalid API URL.');
    }
  };

  const handleReset = () => {
    setErrorMsg(null);
    setSavedMsg(null);
    resetApiBaseUrl();
    setDraftUrl(DEFAULT_API_BASE_URL);
    setSavedMsg(`Reset to default (${DEFAULT_API_BASE_URL}).`);
  };

  return (
    <div className="max-w-2xl space-y-6">
      <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
        <h2 className="text-sm font-semibold text-zinc-200">Backend Connection</h2>
        <p className="mt-1 text-xs text-zinc-400">
          Configure the local WiFi-NetMapper REST &amp; WebSocket daemon URL. Defaults to{' '}
          <code className="font-mono-tabular text-zinc-300">{DEFAULT_API_BASE_URL}</code>.
        </p>

        <form onSubmit={handleSave} className="mt-4 space-y-3">
          <div>
            <label htmlFor="api-base-url" className="block text-xs font-medium text-zinc-300">
              API Base URL
            </label>
            <input
              id="api-base-url"
              type="text"
              value={draftUrl}
              onChange={(e) => setDraftUrl(e.target.value)}
              className="mt-1.5 w-full rounded-md border border-zinc-700 bg-zinc-950 px-3 py-2 font-mono-tabular text-xs text-zinc-100 focus:border-sky-500 focus:outline-none"
            />
          </div>

          {errorMsg && <p className="text-xs text-rose-400">{errorMsg}</p>}
          {savedMsg && <p className="text-xs text-emerald-400">{savedMsg}</p>}

          <div className="flex flex-wrap gap-2">
            <button
              type="submit"
              className="rounded-md border border-sky-500/40 bg-sky-500/15 px-3 py-1.5 text-xs font-medium text-sky-300 hover:bg-sky-500/25"
            >
              Save URL
            </button>
            <button
              type="button"
              onClick={handleReset}
              className="rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-300 hover:bg-zinc-800"
            >
              Reset to Default
            </button>
          </div>
        </form>
      </section>

      <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5">
        <div className="flex items-center justify-between">
          <h2 className="text-sm font-semibold text-zinc-200">WebSocket Stream Status</h2>
          <StatusBadge status={wsStatus} />
        </div>
        <p className="mt-2 text-xs text-zinc-400">
          Reconnect attempts: <span className="font-mono-tabular text-zinc-200">{reconnectAttempts}</span>
        </p>
        <div className="mt-3">
          <button
            type="button"
            onClick={reconnect}
            className="rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-800"
          >
            Reconnect Stream
          </button>
        </div>
      </section>

      <section className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-5 text-xs text-zinc-400">
        <h2 className="text-sm font-semibold text-zinc-200">Local Security Boundary</h2>
        <p className="mt-1.5">
          This frontend communicates exclusively with the configured local daemon endpoint. No
          telemetry, analytics, or external cloud calls are performed.
        </p>
      </section>
    </div>
  );
}
