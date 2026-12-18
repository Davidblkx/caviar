-- Real-world events (concerts, festivals, cinema, travel, etc.) and their attached tickets
-- (stored files, QR payloads, or external links).

CREATE TABLE ticket_events (
    id          TEXT PRIMARY KEY NOT NULL,
    title       TEXT NOT NULL,
    category    TEXT NOT NULL DEFAULT 'other' CHECK (category IN (
                    'concert', 'festival', 'cinema', 'theater', 'sports', 'travel', 'conference', 'other')),
    status      TEXT NOT NULL DEFAULT 'upcoming' CHECK (status IN ('upcoming', 'attended', 'cancelled')),
    event_date  TEXT NOT NULL,
    start_time  TEXT,
    end_date    TEXT,
    end_time    TEXT,
    location    TEXT,
    url         TEXT,
    notes       TEXT,
    user_id     TEXT REFERENCES users (id) ON DELETE SET NULL,
    invoice_id  TEXT REFERENCES invoices (id) ON DELETE SET NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_ticket_events_status_date ON ticket_events (status, event_date, start_time);
CREATE INDEX idx_ticket_events_user ON ticket_events (user_id);
CREATE INDEX idx_ticket_events_invoice ON ticket_events (invoice_id);

CREATE TABLE event_tickets (
    id          TEXT PRIMARY KEY NOT NULL,
    event_id    TEXT NOT NULL REFERENCES ticket_events (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('file', 'qr', 'link')),
    label       TEXT NOT NULL DEFAULT '',
    seat        TEXT,
    file_id     TEXT REFERENCES stored_files (id) ON DELETE SET NULL,
    qr_content  TEXT,
    url         TEXT,
    position    INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_event_tickets_event ON event_tickets (event_id, position, created_at);
CREATE INDEX idx_event_tickets_file ON event_tickets (file_id);
