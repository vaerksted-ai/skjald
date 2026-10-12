//! Local-only removal and the legal-hold rule, as pure functions (docs/SYNC_DESIGN.md sections 6
//! and 7). **Not reachable from the app yet**: nothing calls them outside tests. They exist so the
//! rules are written down and pinned before the engine that will apply remote changes is built.

/// Why a meeting's local copy is being removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalCause {
    /// The person deleted it.
    Person,
    /// The retention schedule removed the text on this device.
    Retention,
    /// Erasure of a person's data ("Remove a person").
    Erasure,
    /// "Delete everything".
    Wipe,
}

/// Does removing a meeting for this cause send a tombstone? Decision 5 (T-28): a retention sweep
/// removes only the local copy and never tombstones; everything a person asks for does.
pub fn tombstones_remote(cause: RemovalCause) -> bool {
    !matches!(cause, RemovalCause::Retention)
}

/// How a retention sweep removes a meeting's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalRemoval {
    /// Today's behaviour: the rows are deleted.
    HardDelete,
    /// Sync is on: the content goes and the `meetings` row stays as a stub with `evicted_at`, so a
    /// pull does not bring the meeting back.
    Evict,
}

pub fn retention_removal(sync_enabled: bool) -> LocalRemoval {
    if sync_enabled {
        LocalRemoval::Evict
    } else {
        LocalRemoval::HardDelete
    }
}

/// A meeting is listed only when it is neither soft-deleted nor evicted. (Every reader that lists
/// sessions adds the same two conditions to its SQL once soft delete is switched on.)
pub fn is_listed(deleted_at: Option<&str>, evicted_at: Option<&str>) -> bool {
    deleted_at.is_none() && evicted_at.is_none()
}

/// What this device holds for a meeting a remote record is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalMeeting {
    /// `meetings.held_at` is set (legal hold).
    pub held: bool,
    /// `meetings.evicted_at` is set (a retention sweep removed the content here).
    pub evicted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteChange {
    /// Someone deleted the meeting.
    Tombstone,
    /// Someone created or edited it.
    Upsert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDecision {
    /// Apply the delete here.
    ApplyDelete,
    /// OPEN LH1 (c): a held meeting is never deleted by a remote tombstone. Keep it, flag it
    /// "deleted elsewhere, kept by hold" and stop syncing that meeting.
    KeepHeldFlagDeletedElsewhere,
    /// Deleted elsewhere while evicted here: remove the stub too.
    PurgeEvictedStub,
    /// OPEN V1: an edit elsewhere does not bring an evicted meeting back.
    SkipStayEvicted,
    /// Merge it in.
    ApplyUpsert,
}

pub fn decide_remote(local: LocalMeeting, change: RemoteChange) -> RemoteDecision {
    match change {
        // A hold wins over everything, including an eviction marker.
        RemoteChange::Tombstone if local.held => RemoteDecision::KeepHeldFlagDeletedElsewhere,
        RemoteChange::Tombstone if local.evicted => RemoteDecision::PurgeEvictedStub,
        RemoteChange::Tombstone => RemoteDecision::ApplyDelete,
        RemoteChange::Upsert if local.evicted => RemoteDecision::SkipStayEvicted,
        RemoteChange::Upsert => RemoteDecision::ApplyUpsert,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retention_sweep_never_tombstones_but_a_person_does() {
        assert!(!tombstones_remote(RemovalCause::Retention));
        for cause in [RemovalCause::Person, RemovalCause::Erasure, RemovalCause::Wipe] {
            assert!(tombstones_remote(cause));
        }
    }

    #[test]
    fn with_sync_off_retention_stays_a_hard_delete() {
        assert_eq!(retention_removal(false), LocalRemoval::HardDelete);
        assert_eq!(retention_removal(true), LocalRemoval::Evict);
    }

    #[test]
    fn deleted_and_evicted_meetings_are_not_listed() {
        assert!(is_listed(None, None));
        assert!(!is_listed(Some("2026-10-12T00:00:00Z"), None));
        assert!(!is_listed(None, Some("2026-10-12T00:00:00Z")));
    }

    #[test]
    fn a_held_meeting_is_never_deleted_by_a_remote_tombstone() {
        for evicted in [false, true] {
            assert_eq!(
                decide_remote(LocalMeeting { held: true, evicted }, RemoteChange::Tombstone),
                RemoteDecision::KeepHeldFlagDeletedElsewhere
            );
        }
    }

    #[test]
    fn a_tombstone_removes_an_ordinary_meeting_and_an_evicted_stub() {
        assert_eq!(decide_remote(LocalMeeting::default(), RemoteChange::Tombstone), RemoteDecision::ApplyDelete);
        assert_eq!(
            decide_remote(LocalMeeting { held: false, evicted: true }, RemoteChange::Tombstone),
            RemoteDecision::PurgeEvictedStub
        );
    }

    #[test]
    fn an_edit_elsewhere_does_not_bring_an_evicted_meeting_back() {
        assert_eq!(decide_remote(LocalMeeting { held: false, evicted: true }, RemoteChange::Upsert), RemoteDecision::SkipStayEvicted);
        assert_eq!(decide_remote(LocalMeeting::default(), RemoteChange::Upsert), RemoteDecision::ApplyUpsert);
        // A hold only protects against deletion; ordinary edits still merge.
        assert_eq!(decide_remote(LocalMeeting { held: true, evicted: false }, RemoteChange::Upsert), RemoteDecision::ApplyUpsert);
    }
}
