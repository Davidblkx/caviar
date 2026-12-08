import { lazy, Suspense } from "react";
import { Route, Routes } from "react-router-dom";
import WorkflowList from "../features/workflows/WorkflowList.tsx";
import { Spinner } from "../components/ui.tsx";

// The studio pulls in React Flow: load it only when a workflow is opened.
const WorkflowStudioPage = lazy(() => import("../features/workflows/WorkflowStudioPage.tsx"));

export default function WorkflowsPage() {
  return (
    <Routes>
      <Route index element={<WorkflowList />} />
      <Route
        path=":id"
        element={
          <Suspense fallback={<Spinner label="Loading studio…" />}>
            <WorkflowStudioPage />
          </Suspense>
        }
      />
    </Routes>
  );
}
