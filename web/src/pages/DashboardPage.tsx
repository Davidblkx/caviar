import PageHeader, { Placeholder } from "../components/PageHeader.tsx";

export default function DashboardPage() {
  return (
    <>
      <PageHeader title="Dashboard" />
      <Placeholder milestone="M3.1">System health, recent runs and items waiting on you.</Placeholder>
    </>
  );
}
