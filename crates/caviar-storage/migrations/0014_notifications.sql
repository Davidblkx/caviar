CREATE TABLE notifications (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    severity TEXT NOT NULL DEFAULT 'info'
        CHECK (severity IN ('info', 'warning', 'error', 'action')),
    link_type TEXT
        CHECK (link_type IS NULL OR link_type IN ('job', 'invoice', 'package', 'event')),
    link_id TEXT,
    job_id TEXT,
    read_at TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_notifications_created_at ON notifications (created_at DESC);
CREATE INDEX idx_notifications_unread ON notifications (read_at) WHERE read_at IS NULL;

-- `endpoint` is a capability URL: whoever has it can push to the device.
CREATE TABLE push_devices (
    id TEXT PRIMARY KEY NOT NULL,
    client_device_id TEXT NOT NULL UNIQUE,
    api_token_id TEXT REFERENCES api_tokens(id) ON DELETE CASCADE,
    device_name TEXT NOT NULL,
    endpoint TEXT NOT NULL UNIQUE,
    -- Web Push encryption keys of the device, both or neither.
    p256dh TEXT,
    auth TEXT,
    last_error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK ((p256dh IS NULL) = (auth IS NULL))
);

CREATE INDEX idx_push_devices_token ON push_devices (api_token_id);
