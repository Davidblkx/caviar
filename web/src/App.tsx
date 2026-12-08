import { Navigate, Route, Routes } from "react-router-dom";
import AppShell from "./components/AppShell.tsx";
import { RequireAuth } from "./features/auth/AuthContext.tsx";
import DashboardPage from "./pages/DashboardPage.tsx";
import ActionNeededPage from "./pages/ActionNeededPage.tsx";
import WorkflowsPage from "./pages/WorkflowsPage.tsx";
import JobsPage from "./pages/JobsPage.tsx";
import FinancePage from "./pages/FinancePage.tsx";
import PackagesPage from "./pages/PackagesPage.tsx";
import SettingsPage from "./pages/SettingsPage.tsx";
import LoginPage from "./pages/LoginPage.tsx";

export default function App() {
  return (
    <Routes>
      <Route path="/login" element={<LoginPage />} />
      <Route element={<RequireAuth />}>
        <Route element={<AppShell />}>
          <Route index element={<DashboardPage />} />
          <Route path="action-needed" element={<ActionNeededPage />} />
          <Route path="workflows/*" element={<WorkflowsPage />} />
          <Route path="jobs/*" element={<JobsPage />} />
          <Route path="finance/*" element={<FinancePage />} />
          <Route path="packages/*" element={<PackagesPage />} />
          <Route path="settings/*" element={<SettingsPage />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Route>
      </Route>
    </Routes>
  );
}
