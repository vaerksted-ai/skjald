-- The other attendees' names of the calendar event a session was recorded for (the person
-- themself is not in it), as a JSON array of strings. They are offered as one-tap names when
-- naming the speakers of this session. NULL for every session without an event, or whose event
-- had no other attendees. The names stay on this device; erasure scrubs them (privacy/erasure.rs).
ALTER TABLE meetings ADD COLUMN calendar_attendees TEXT;
