-- Human-in-the-loop pause/resume support on queue_jobs (v0.3.0).

ALTER TABLE queue_jobs ADD COLUMN input_request_json TEXT;
