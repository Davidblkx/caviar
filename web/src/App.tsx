import { lazy, Suspense } from "react";
import { Navigate, Route, Routes } from "react-router-dom";
import AppShell from "./components/AppShell.tsx";
import { RequireAuth } from "./features/auth/AuthContext.tsx";
import DashboardPage from "./pages/DashboardPage.tsx";
import ActionNeededPage from "./pages/ActionNeededPage.tsx";
import WorkflowsPage from "./pages/WorkflowsPage.tsx";
import JobsPage from "./pages/JobsPage.tsx";
import FinancePage from "./pages/FinancePage.tsx";
import PackagesPage from "./pages/PackagesPage.tsx";
import EventsPage from "./pages/EventsPage.tsx";
import SettingsPage from "./pages/SettingsPage.tsx";
import TypesPage from "./pages/TypesPage.tsx";
import LoginPage from "./pages/LoginPage.tsx";
import { Spinner } from "./components/ui.tsx";

// Job details draw the workflow with React Flow: load them on demand.
const JobDetailPage = lazy(() => import("./features/jobs/JobDetailPage.tsx"));

export default function App() {
  return (
    <Routes>
      <Route path="/login" element={<LoginPage />} />
      <Route element={<RequireAuth />}>
        <Route element={<AppShell />}>
          <Route index element={<DashboardPage />} />
          <Route path="action-needed" element={<ActionNeededPage />} />
          <Route path="workflows/*" element={<WorkflowsPage />} />
          <Route path="types" element={<TypesPage />} />
          <Route path="jobs" element={<JobsPage />} />
          <Route
            path="jobs/:id"
            element={
              <Suspense fallback={<Spinner />}>
                <JobDetailPage source="job" />
              </Suspense>
            }
          />
          <Route
            path="history/:id"
            element={
              <Suspense fallback={<Spinner />}>
                <JobDetailPage source="history" />
              </Suspense>
            }
          />
          <Route path="finance/*" element={<FinancePage />} />
          <Route path="packages/*" element={<PackagesPage />} />
          <Route path="events" element={<EventsPage />} />
          <Route path="settings/*" element={<SettingsPage />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Route>
      </Route>
    </Routes>
  );
}
