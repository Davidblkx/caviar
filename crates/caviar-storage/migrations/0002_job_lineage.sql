-- Workflow ids of the jobs whose events led to this job (root first, excluding the job's
-- own workflow). The event loop guard refuses to start a workflow already in the emitting
-- job's chain, while sibling jobs from one fan-out all run.
ALTER TABLE jobs ADD COLUMN ancestor_workflows_json TEXT NOT NULL DEFAULT '[]';
