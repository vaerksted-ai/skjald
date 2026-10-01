-- Which calendar event a session was recorded for, when the recording started from a meeting
-- reminder or the Home "Today" row: the provider's event id and where it came from
-- ('apple' | 'google' | 'microsoft'). Both stay NULL for every other session. A later feature
-- reads this to write the outcome back into the event; nothing writes to the calendar yet.
ALTER TABLE meetings ADD COLUMN calendar_event_id TEXT;
ALTER TABLE meetings ADD COLUMN calendar_source TEXT;
