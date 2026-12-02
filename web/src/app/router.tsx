import { BrowserRouter, Navigate, Route, Routes } from 'react-router-dom';
import { AppShell } from '../components/layout/AppShell';
import { DashboardPage } from '../features/dashboard/DashboardPage';
import { DeviceDetailPage } from '../features/devices/DeviceDetailPage';
import { DevicesPage } from '../features/devices/DevicesPage';
import { EventsPage } from '../features/events/EventsPage';
import { NetworkPage } from '../features/network/NetworkPage';
import { SettingsPage } from '../features/settings/SettingsPage';
import { TopologyPage } from '../features/topology/TopologyPage';

export function AppRoutes() {
  return (
    <Routes>
      <Route element={<AppShell />}>
        <Route path="/" element={<DashboardPage />} />
        <Route path="/devices" element={<DevicesPage />} />
        <Route path="/devices/:id" element={<DeviceDetailPage />} />
        <Route path="/network" element={<NetworkPage />} />
        <Route path="/topology" element={<TopologyPage />} />
        <Route path="/events" element={<EventsPage />} />
        <Route path="/settings" element={<SettingsPage />} />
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
