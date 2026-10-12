//! To-do ticks: which of an outcome's actions the person has ticked off, stored in the
//! database so they survive "Write it up again", reach Copy and the exports, and are the
//! same on every device once sync exists (they used to live in each device's
//! localStorage / UserDefaults, keyed by index, which put them on the wrong item after a
//! rewrite).
//!
//! An action has no id of its own: the outcome is stored as markdown and parsed every time.
//! So a tick is keyed by a hash of the item's normalised text (`item_key`). A rewritten outcome
//! keeps the tick on an item whose text is still the same and loses it on one whose text
//! changed, which is the rule the design asks for.

use super::outcome::{parse_outcome_markdown, split_owner, split_timestamp};
use sha2::{Digest, Sha256};
use crate::sync::journal::{self, ObjectKind};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

/// The stable key of an outcome item: the text trimmed, inner whitespace collapsed and
/// lowercased, then the first 16 hex digits of its SHA-256. Punctuation is kept, so "Ship it"
/// and "Ship it." are two items; a change in spacing or case is not.
pub fn item_key(text: &str) -> String {
    let normalised = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let digest = Sha256::digest(normalised.as_bytes());
    hex::encode(&digest[..8])
}

/// The key of an action as the outcome lists it ("[21:14] Re-cut the plan — Owner: Mette"): the
/// timestamp and the owner are split off first, so the key is the task's text alone, the same
/// text the session screen shows.
pub fn action_key(item: &str) -> String {
    let (_, text) = split_timestamp(item);
    let (task, _) = split_owner(&text);
    item_key(&task)
}

/// The keys of the items ticked off in a meeting.
pub async fn load_ticks(pool: &SqlitePool, meeting_id: &str) -> Result<HashSet<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT item_key FROM outcome_ticks WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// Ticks an item off, or clears it. Ticking an item twice keeps the first time.
pub async fn set_tick(pool: &SqlitePool, meeting_id: &str, item_key: &str, done: bool) -> Result<(), String> {
    let result = set_tick_in_tx(pool, meeting_id, item_key, done).await;
    result.map_err(|e| match e {
        sqlx::Error::Database(ref db) if db.is_foreign_key_violation() => "Session not found".to_string(),
        other => format!("Failed to save the tick: {}", other),
    })
}

/// The tick and its journal record (nothing is recorded unless sync is on) in one transaction.
async fn set_tick_in_tx(pool: &SqlitePool, meeting_id: &str, item_key: &str, done: bool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    if done {
        sqlx::query(
            "INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES (?, ?, ?)
             ON CONFLICT(meeting_id, item_key) DO NOTHING",
        )
        .bind(meeting_id)
        .bind(item_key)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("DELETE FROM outcome_ticks WHERE meeting_id = ? AND item_key = ?")
            .bind(meeting_id)
            .bind(item_key)
            .execute(&mut *tx)
            .await?;
    }
    // The whole tick set is one object (an add-wins set), so ticking and unticking both change it.
    journal::record_upsert(&mut tx, ObjectKind::Ticks, &journal::ids::ticks(meeting_id)).await?;
    tx.commit().await
}

/// Drops the ticks that no longer match an action of the stored outcome. Run after the
/// erasure tools rewrite or blank an outcome: a key is only a hash of an item's text, but a
/// tick on an item that no longer exists is a stale record of what it said.
pub async fn prune_stale(conn: &mut SqliteConnection, meeting_id: &str) -> Result<u64, sqlx::Error> {
    let stored: Option<(Option<String>,)> = sqlx::query_as("SELECT result FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(&mut *conn)
        .await?;
    let keys: Vec<String> = stored
        .and_then(|r| r.0)
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|v| v.get("markdown").and_then(|m| m.as_str()).map(str::to_owned))
        .map(|markdown| parse_outcome_markdown(&markdown).actions.iter().map(|a| action_key(a)).collect())
        .unwrap_or_default();
    let existing: Vec<(String,)> = sqlx::query_as("SELECT item_key FROM outcome_ticks WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_all(&mut *conn)
        .await?;
    let mut dropped = 0;
    for (key,) in existing {
        if !keys.contains(&key) {
            sqlx::query("DELETE FROM outcome_ticks WHERE meeting_id = ? AND item_key = ?")
                .bind(meeting_id)
                .bind(&key)
                .execute(&mut *conn)
                .await?;
            dropped += 1;
        }
    }
    if dropped > 0 {
        journal::record_upsert(&mut *conn, ObjectKind::Ticks, &journal::ids::ticks(meeting_id)).await?;
    }
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn seed(pool: &SqlitePool, id: &str, markdown: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind("Q3")
            .bind(chrono::Utc::now())
            .bind(chrono::Utc::now())
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result)
             VALUES (?, 'completed', ?, ?, ?)",
        )
        .bind(id)
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(serde_json::json!({ "markdown": markdown }).to_string())
        .execute(pool)
        .await
        .unwrap();
    }

    #[test]
    fn the_key_ignores_spacing_and_case_but_not_words() {
        assert_eq!(item_key("Re-cut the  QA plan"), item_key("  re-cut the qa plan "));
        assert_eq!(item_key("Ship it"), item_key("ship\tit"));
        assert_ne!(item_key("Ship it"), item_key("Ship it."));
        assert_ne!(item_key("Ship it"), item_key("Ship them"));
        assert_eq!(item_key("x").len(), 16);
        assert!(item_key("x").chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn an_action_is_keyed_by_its_task_alone() {
        assert_eq!(action_key("[21:14] Re-cut the QA plan — Owner: Mette"), item_key("Re-cut the QA plan"));
        assert_eq!(action_key("Re-cut the QA plan (21:14)"), item_key("Re-cut the QA plan"));
        assert_eq!(action_key("Write docs"), item_key("Write docs"));
    }

    #[tokio::test]
    async fn ticks_are_set_cleared_and_read_back() {
        let pool = test_pool().await;
        seed(&pool, "m1", "## Action items\n- Ship it\n- Write docs").await;
        let ship = item_key("Ship it");
        set_tick(&pool, "m1", &ship, true).await.unwrap();
        set_tick(&pool, "m1", &ship, true).await.unwrap();
        assert_eq!(load_ticks(&pool, "m1").await.unwrap(), HashSet::from([ship.clone()]));
        set_tick(&pool, "m1", &ship, false).await.unwrap();
        assert!(load_ticks(&pool, "m1").await.unwrap().is_empty());
        set_tick(&pool, "m1", &ship, false).await.unwrap(); // clearing twice is fine
    }

    #[tokio::test]
    async fn a_tick_needs_its_meeting_and_goes_with_it() {
        let pool = test_pool().await;
        seed(&pool, "m1", "## Action items\n- Ship it").await;
        assert_eq!(set_tick(&pool, "nope", &item_key("x"), true).await.unwrap_err(), "Session not found");
        set_tick(&pool, "m1", &item_key("Ship it"), true).await.unwrap();
        sqlx::query("DELETE FROM meetings WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert!(load_ticks(&pool, "m1").await.unwrap().is_empty(), "the tick cascades with the meeting");
    }

    #[tokio::test]
    async fn pruning_keeps_only_ticks_on_the_stored_actions() {
        let pool = test_pool().await;
        seed(&pool, "m1", "## Action items\n- [21:14] Ship it — Owner: Mette\n- Write docs").await;
        set_tick(&pool, "m1", &item_key("Ship it"), true).await.unwrap();
        set_tick(&pool, "m1", &item_key("Gone"), true).await.unwrap();
        // The test pool has one connection: take it only for the call.
        assert_eq!(prune_stale(&mut *pool.acquire().await.unwrap(), "m1").await.unwrap(), 1);
        assert_eq!(load_ticks(&pool, "m1").await.unwrap(), HashSet::from([item_key("Ship it")]));
        // A blanked outcome has no actions: everything goes.
        sqlx::query("UPDATE summary_processes SET result = NULL WHERE meeting_id = 'm1'").execute(&pool).await.unwrap();
        assert_eq!(prune_stale(&mut *pool.acquire().await.unwrap(), "m1").await.unwrap(), 1);
        assert!(load_ticks(&pool, "m1").await.unwrap().is_empty());
    }
}
