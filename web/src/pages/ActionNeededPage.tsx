import PageHeader from "../components/PageHeader.tsx";
import { EmptyState, ErrorBanner, Spinner } from "../components/ui.tsx";
import { useWaitingJobs } from "../api/queries.ts";
import ActionCard from "../features/action-needed/ActionCard.tsx";
import { useNow } from "../lib/useNow.ts";

export default function ActionNeededPage() {
  const waiting = useWaitingJobs();
  const now = useNow();
  const jobs = [...(waiting.data?.jobs ?? [])].sort((a, b) => a.updated_at.localeCompare(b.updated_at));
  return (
    <>
      <PageHeader title={`Action Needed${waiting.data ? ` (${waiting.data.waiting_user_count})` : ""}`} />
      <div className="p-6">
        {waiting.error ? (
          <ErrorBanner error={waiting.error} onRetry={() => void waiting.refetch()} />
        ) : !waiting.data ? (
          <Spinner />
        ) : jobs.length === 0 ? (
          <EmptyState>Nothing is waiting for you.</EmptyState>
        ) : (
          <div className="grid grid-cols-1 gap-4 min-[1280px]:grid-cols-2 min-[1920px]:grid-cols-3">
            {jobs.map((job) => (
              <ActionCard key={job.id} job={job} now={now} />
            ))}
          </div>
        )}
      </div>
    </>
  );
}
