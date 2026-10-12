-- To-do ticks: which of an outcome's actions the person has ticked off. Kept in the
-- core (not per device) so they survive "Write it up again", reach Copy and the
-- exports, and can sync later. An action has no id of its own, so item_key is a
-- hash of its normalised text (sessions/ticks.rs): a rewritten item with the same
-- text keeps its tick, one whose text changed starts unticked.
CREATE TABLE IF NOT EXISTS outcome_ticks (
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    done_at TEXT NOT NULL,
    PRIMARY KEY (meeting_id, item_key)
);
