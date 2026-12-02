import { useState } from 'react';
import { NavLink, Outlet, useLocation } from 'react-router-dom';
import {
  Activity,
  Cpu,
  LayoutDashboard,
  Menu,
  Network,
  Radar,
  Settings,
  Share2,
  Wifi,
  WifiOff,
  X,
} from 'lucide-react';
import { useApiSettings, useLiveEvents } from '../../app/providers';
import { useHealthQuery, useNetworkQuery, useTriggerScanMutation } from '../../hooks/useApiQueries';
import { ApiClientError } from '../../lib/api-client';
import { StatusBadge } from '../common/StatusBadge';

const NAV_ITEMS = [
  { to: '/', label: 'Dashboard', icon: LayoutDashboard, end: true },
  { to: '/devices', label: 'Devices', icon: Cpu, end: false },
  { to: '/network', label: 'Network', icon: Network, end: false },
  { to: '/topology', label: 'Topology', icon: Share2, end: false },
  { to: '/events', label: 'Events', icon: Activity, end: false },
  { to: '/settings', label: 'Settings', icon: Settings, end: false },
] as const;

const ROUTE_TITLES: Record<string, string> = {
  '/': 'Dashboard',
  '/devices': 'Devices',
  '/network': 'Network',
  '/topology': 'Topology',
  '/events': 'Events',
  '/settings': 'Settings',
};

export function AppShell() {
  const [mobileOpen, setMobileOpen] = useState(false);
  const location = useLocation();
  const { apiBaseUrl } = useApiSettings();
  const { status: wsStatus } = useLiveEvents();

  const healthQuery = useHealthQuery(apiBaseUrl);
  const networkQuery = useNetworkQuery(apiBaseUrl);
  const scanMutation = useTriggerScanMutation(apiBaseUrl);

  const pageTitle = location.pathname.startsWith('/devices/')
    ? 'Device Details'
    : (ROUTE_TITLES[location.pathname] ?? 'Wi-Fi Network Map');

  const backendConnected = healthQuery.isSuccess && healthQuery.data.status === 'ok';
  const scanErrorMsg =
    scanMutation.error instanceof ApiClientError
      ? scanMutation.error.message
      : scanMutation.error
        ? 'Failed to trigger scan.'
        : null;

  return (
    <div className="flex min-h-screen bg-zinc-950 text-zinc-100">
      {/* Mobile backdrop */}
      {mobileOpen && (
        <div
          className="fixed inset-0 z-30 bg-black/60 lg:hidden"
          onClick={() => setMobileOpen(false)}
          aria-hidden="true"
        />
      )}

      {/* Sidebar */}
      <aside
        className={`fixed inset-y-0 left-0 z-40 flex w-60 flex-col border-r border-zinc-800 bg-zinc-950 transition-transform duration-150 lg:static lg:translate-x-0 ${
          mobileOpen ? 'translate-x-0' : '-translate-x-full'
        }`}
      >
        <div className="flex h-14 items-center justify-between border-b border-zinc-800 px-4">
          <div className="flex items-center gap-2.5">
            <Radar className="h-5 w-5 text-sky-400" />
            <span className="text-sm font-semibold tracking-tight text-zinc-100">
              WiFi-NetMapper
            </span>
          </div>
          <button
            type="button"
            aria-label="Close navigation menu"
            onClick={() => setMobileOpen(false)}
            className="rounded p-1 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100 lg:hidden"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <nav aria-label="Primary navigation" className="flex-1 space-y-1 p-3">
          {NAV_ITEMS.map(({ to, label, icon: Icon, end }) => (
            <NavLink
              key={to}
              to={to}
              end={end}
              onClick={() => setMobileOpen(false)}
              className={({ isActive }) =>
                `flex items-center gap-2.5 rounded-md px-3 py-2 text-sm font-medium transition-colors ${
                  isActive
                    ? 'bg-zinc-800/90 text-zinc-100'
                    : 'text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200'
                }`
              }
            >
              <Icon className="h-4 w-4 shrink-0" />
              <span>{label}</span>
            </NavLink>
          ))}
        </nav>

        <div className="border-t border-zinc-800 p-3 text-xs text-zinc-500">
          <div className="truncate font-mono-tabular">{apiBaseUrl}</div>
          <div className="mt-1">
            {healthQuery.isSuccess ? `Daemon v${healthQuery.data.version}` : 'Local-first monitor'}
          </div>
        </div>
      </aside>

      {/* Main Column */}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-20 flex min-h-14 flex-wrap items-center justify-between gap-3 border-b border-zinc-800 bg-zinc-950/95 px-4 py-2 backdrop-blur sm:px-6">
          <div className="flex items-center gap-3">
            <button
              type="button"
              aria-label="Open navigation menu"
              onClick={() => setMobileOpen(true)}
              className="rounded border border-zinc-800 p-1.5 text-zinc-300 hover:bg-zinc-900 lg:hidden"
            >
              <Menu className="h-4 w-4" />
            </button>
            <h1 className="text-base font-semibold text-zinc-100">{pageTitle}</h1>
          </div>

          <div className="flex flex-wrap items-center gap-2.5 text-xs">
            {/* Network context indicator */}
            <div className="hidden items-center gap-1.5 rounded border border-zinc-800 bg-zinc-900/70 px-2.5 py-1 text-zinc-300 sm:inline-flex">
              {networkQuery.isSuccess ? (
                <>
                  <Wifi className="h-3.5 w-3.5 text-emerald-400" />
                  <span className="font-mono-tabular">
                    {networkQuery.data.interface.name} · {networkQuery.data.address}
                  </span>
                </>
              ) : (
                <>
                  <WifiOff className="h-3.5 w-3.5 text-zinc-500" />
                  <span className="text-zinc-400">No Active Network</span>
                </>
              )}
            </div>

            {/* Backend status */}
            <div className="inline-flex items-center gap-1.5">
              <span className="hidden text-zinc-500 md:inline">API:</span>
              <StatusBadge
                status={backendConnected ? 'connected' : 'disconnected'}
                label={backendConnected ? 'Online' : 'Offline'}
              />
            </div>

            {/* WebSocket status */}
            <div className="inline-flex items-center gap-1.5">
              <span className="hidden text-zinc-500 md:inline">WS:</span>
              <StatusBadge status={wsStatus} />
            </div>

            {/* Manual scan trigger */}
            <button
              type="button"
              disabled={!backendConnected || scanMutation.isPending}
              onClick={() => scanMutation.mutate()}
              className="inline-flex items-center gap-1.5 rounded-md border border-sky-500/40 bg-sky-500/15 px-3 py-1.5 text-xs font-medium text-sky-300 hover:bg-sky-500/25 disabled:cursor-not-allowed disabled:opacity-50"
            >
              <Radar className={`h-3.5 w-3.5 ${scanMutation.isPending ? 'animate-spin' : ''}`} />
              <span>{scanMutation.isPending ? 'Scanning...' : 'Scan Network'}</span>
            </button>
          </div>
        </header>

        {/* Scan feedback bar */}
        {(scanErrorMsg || scanMutation.isSuccess) && (
          <div className="border-b border-zinc-800 bg-zinc-900/80 px-4 py-2 text-xs sm:px-6">
            {scanErrorMsg && (
              <span className="text-rose-300">Scan failed: {scanErrorMsg}</span>
            )}
            {scanMutation.isSuccess && (
              <span className="text-emerald-300">
                Scan completed in {scanMutation.data.duration_ms}ms —{' '}
                {scanMutation.data.devices_discovered} discovered, {scanMutation.data.persisted}{' '}
                persisted
                {scanMutation.data.degraded ? ' (partial discovery permissions)' : ''}.
              </span>
            )}
          </div>
        )}

        <main className="flex-1 p-4 sm:p-6">
          <div className="mx-auto max-w-7xl">
            <Outlet />
          </div>
        </main>
      </div>
    </div>
  );
}
