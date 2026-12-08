-- Archived jobs keep the workflow graph they ran and each node's last result, so a
-- finished job can still be inspected step by step on the canvas.
ALTER TABLE job_history ADD COLUMN workflow_snapshot_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE job_history ADD COLUMN results_json TEXT NOT NULL DEFAULT '{}';
