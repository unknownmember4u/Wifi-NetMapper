import { lazy, Suspense } from 'react';
import { BrowserRouter, Navigate, Route, Routes } from 'react-router-dom';
import { LoadingState } from '../components/common/StatePanel';
import { AppShell } from '../components/layout/AppShell';
import { DashboardPage } from '../features/dashboard/DashboardPage';

const DevicesPage = lazy(() =>
  import('../features/devices/DevicesPage').then((m) => ({ default: m.DevicesPage })),
);
const DeviceDetailPage = lazy(() =>
  import('../features/devices/DeviceDetailPage').then((m) => ({ default: m.DeviceDetailPage })),
);
const NetworkPage = lazy(() =>
  import('../features/network/NetworkPage').then((m) => ({ default: m.NetworkPage })),
);
const TopologyPage = lazy(() =>
  import('../features/topology/TopologyPage').then((m) => ({ default: m.TopologyPage })),
);
const EventsPage = lazy(() =>
  import('../features/events/EventsPage').then((m) => ({ default: m.EventsPage })),
);
const SettingsPage = lazy(() =>
  import('../features/settings/SettingsPage').then((m) => ({ default: m.SettingsPage })),
);

function withRouteSuspense(node: React.ReactNode) {
  return <Suspense fallback={<LoadingState message="Loading page..." />}>{node}</Suspense>;
}

export function AppRoutes() {
  return (
    <Routes>
      <Route element={<AppShell />}>
        <Route path="/" element={<DashboardPage />} />
        <Route path="/devices" element={withRouteSuspense(<DevicesPage />)} />
        <Route path="/devices/:id" element={withRouteSuspense(<DeviceDetailPage />)} />
        <Route path="/network" element={withRouteSuspense(<NetworkPage />)} />
        <Route path="/topology" element={withRouteSuspense(<TopologyPage />)} />
        <Route path="/events" element={withRouteSuspense(<EventsPage />)} />
        <Route path="/settings" element={withRouteSuspense(<SettingsPage />)} />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Route>
    </Routes>
  );
}

export function AppRouter() {
  return (
    <BrowserRouter>
      <AppRoutes />
    </BrowserRouter>
  );
}
