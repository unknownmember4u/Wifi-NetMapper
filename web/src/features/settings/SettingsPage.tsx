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
      <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
        <h2 className="text-sm font-semibold text-stone-900">Backend Connection</h2>
        <p className="mt-1 text-xs text-stone-600">
          Configure the local WiFi-NetMapper REST &amp; WebSocket daemon URL. Defaults to{' '}
          <code className="font-mono-tabular text-stone-800">{DEFAULT_API_BASE_URL}</code>.
        </p>

        <form onSubmit={handleSave} className="mt-4 space-y-3">
          <div>
            <label htmlFor="api-base-url" className="block text-xs font-medium text-stone-700">
              API Base URL
            </label>
            <input
              id="api-base-url"
              type="text"
              value={draftUrl}
              onChange={(e) => setDraftUrl(e.target.value)}
              className="mt-1.5 w-full rounded-md border border-stone-300 bg-[#fbfaf7] px-3 py-2 font-mono-tabular text-xs text-stone-900 focus:border-sky-600 focus:bg-white focus:outline-none"
            />
          </div>

          {errorMsg && <p className="text-xs text-rose-700">{errorMsg}</p>}
          {savedMsg && <p className="text-xs text-emerald-700">{savedMsg}</p>}

          <div className="flex flex-wrap gap-2">
            <button
              type="submit"
              className="rounded-md border border-sky-700 bg-sky-700 px-3 py-1.5 text-xs font-medium text-white shadow-xs hover:bg-sky-800"
            >
              Save URL
            </button>
            <button
              type="button"
              onClick={handleReset}
              className="rounded-md border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100"
            >
              Reset to Default
            </button>
          </div>
        </form>
      </section>

      <section className="rounded-lg border border-stone-200 bg-white p-5 shadow-xs">
        <div className="flex items-center justify-between">
          <h2 className="text-sm font-semibold text-stone-900">WebSocket Stream Status</h2>
          <StatusBadge status={wsStatus} />
        </div>
        <p className="mt-2 text-xs text-stone-600">
          Reconnect attempts:{' '}
          <span className="font-mono-tabular text-stone-900">{reconnectAttempts}</span>
        </p>
        <div className="mt-3">
          <button
            type="button"
            onClick={reconnect}
            className="rounded-md border border-stone-300 bg-white px-3 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100"
          >
            Reconnect Stream
          </button>
        </div>
      </section>

      <section className="rounded-lg border border-stone-200 bg-white p-5 text-xs text-stone-600 shadow-xs">
        <h2 className="text-sm font-semibold text-stone-900">Local Security Boundary</h2>
        <p className="mt-1.5">
          This frontend communicates exclusively with the configured local daemon endpoint. No
          telemetry, analytics, or external cloud calls are performed.
        </p>
      </section>
    </div>
  );
}
