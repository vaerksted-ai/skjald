use crate::database::models::Tag;
use crate::sync::journal::{self, ObjectKind};
use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

/// Tags are free text, one per meeting, unique case-insensitively
/// (`tags.name COLLATE NOCASE`). `meetings.tag` and `webhooks.auto_tag`
/// reference `tags(name)` with `ON UPDATE CASCADE ON DELETE SET NULL`, so a
/// rename reaches every meeting and rule, and a delete untags meetings and drops
/// the rule -- neither ever deletes a meeting.
pub struct TagsRepository;

#[derive(Debug, thiserror::Error)]
pub enum TagError {
    #[error("A tag needs a name")]
    Empty,
    #[error("There is already a tag called \"{0}\"")]
    Exists(String),
    #[error("Tag not found")]
    NotFound,
    #[error(transparent)]
    Db(#[from] SqlxError),
}

impl TagsRepository {
    pub async fn list(pool: &SqlitePool) -> Result<Vec<Tag>, SqlxError> {
        sqlx::query_as::<_, Tag>("SELECT * FROM tags ORDER BY created_at ASC, name ASC")
            .fetch_all(pool)
            .await
    }

    pub async fn get(pool: &SqlitePool, name: &str) -> Result<Option<Tag>, SqlxError> {
        sqlx::query_as::<_, Tag>("SELECT * FROM tags WHERE name = ?")
            .bind(name.trim())
            .fetch_optional(pool)
            .await
    }

    /// Returns the tag matching `name` case-insensitively, creating it if it
    /// doesn't exist yet. The stored casing is whichever was created first.
    pub async fn ensure(pool: &SqlitePool, name: &str) -> Result<Tag, TagError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TagError::Empty);
        }
        let mut tx = pool.begin().await?;
        let created = sqlx::query("INSERT OR IGNORE INTO tags (name, created_at) VALUES (?, ?)")
            .bind(name)
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;
        if created.rows_affected() > 0 {
            // Dormant: records nothing unless sync is on (and then the tag gets its stable id).
            if let Some(id) = journal::tag_object_id(&mut tx, name).await? {
                journal::record_upsert(&mut tx, ObjectKind::Tag, &journal::ids::tag(&id)).await?;
            }
        }
        tx.commit().await?;
        Self::get(pool, name).await?.ok_or(TagError::NotFound)
    }

    /// Renames a tag everywhere. Changing only the casing of a tag is allowed;
    /// renaming onto a *different* existing tag is refused rather than merged.
    pub async fn rename(pool: &SqlitePool, from: &str, to: &str) -> Result<Tag, TagError> {
        let to = to.trim();
        if to.is_empty() {
            return Err(TagError::Empty);
        }
        let current = Self::get(pool, from).await?.ok_or(TagError::NotFound)?;
        if !current.name.eq_ignore_ascii_case(to) {
            if let Some(existing) = Self::get(pool, to).await? {
                return Err(TagError::Exists(existing.name));
            }
        }
        let mut tx = pool.begin().await?;
        sqlx::query("UPDATE tags SET name = ? WHERE name = ?")
            .bind(to)
            .bind(&current.name)
            .execute(&mut *tx)
            .await?;
        // A tag has a stable id, so a rename is an update of one object. The meetings that carry it
        // refer to it by that id and did not change.
        if let Some(id) = journal::tag_object_id(&mut tx, to).await? {
            journal::record_upsert(&mut tx, ObjectKind::Tag, &journal::ids::tag(&id)).await?;
        }
        tx.commit().await?;
        Self::get(pool, to).await?.ok_or(TagError::NotFound)
    }

    pub async fn delete(pool: &SqlitePool, name: &str) -> Result<bool, SqlxError> {
        let mut tx = pool.begin().await?;
        // The meetings that carry the tag are untagged by the foreign key: read them first.
        journal::record_meetings_with_tag(&mut tx, name.trim()).await?;
        let tag_id = journal::tag_object_id(&mut tx, name.trim()).await?;
        let result = sqlx::query("DELETE FROM tags WHERE name = ?")
            .bind(name.trim())
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() > 0 {
            if let Some(id) = tag_id {
                journal::record_delete(&mut tx, ObjectKind::Tag, &journal::ids::tag(&id)).await?;
            }
        }
        tx.commit().await?;
        Ok(result.rows_affected() > 0)
    }

    /// Tags a meeting (creating the tag if needed), or untags it with `None`.
    /// Never sends anything: a rule only acts when a future outcome is written.
    pub async fn set_meeting_tag(
        pool: &SqlitePool,
        meeting_id: &str,
        tag: Option<&str>,
    ) -> Result<Option<Tag>, TagError> {
        let tag = match tag.map(str::trim).filter(|t| !t.is_empty()) {
            Some(name) => Some(Self::ensure(pool, name).await?),
            None => None,
        };
        let mut tx = pool.begin().await?;
        let result = sqlx::query("UPDATE meetings SET tag = ?, updated_at = ? WHERE id = ?")
            .bind(tag.as_ref().map(|t| t.name.as_str()))
            .bind(Utc::now())
            .bind(meeting_id)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(TagError::Db(SqlxError::RowNotFound));
        }
        journal::record_upsert(&mut tx, ObjectKind::Meeting, &journal::ids::meeting(meeting_id)).await?;
        tx.commit().await?;
        Ok(tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::test_support::test_pool;

    async fn insert_meeting(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(format!("meeting {id}"))
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
    }

    async fn meeting_tag(pool: &SqlitePool, id: &str) -> Option<String> {
        sqlx::query_as::<_, (Option<String>,)>("SELECT tag FROM meetings WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
            .0
    }

    #[tokio::test]
    async fn ensure_is_case_insensitive_and_keeps_first_casing() {
        let pool = test_pool().await;
        let a = TagsRepository::ensure(&pool, "Roadmap").await.unwrap();
        let b = TagsRepository::ensure(&pool, "  roadMAP ").await.unwrap();
        assert_eq!(a.name, "Roadmap");
        assert_eq!(b.name, "Roadmap");
        assert_eq!(TagsRepository::list(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn empty_tag_is_refused() {
        let pool = test_pool().await;
        assert!(matches!(TagsRepository::ensure(&pool, "   ").await, Err(TagError::Empty)));
    }

    #[tokio::test]
    async fn set_meeting_tag_uses_canonical_name() {
        let pool = test_pool().await;
        insert_meeting(&pool, "m1").await;
        TagsRepository::ensure(&pool, "Bergman").await.unwrap();
        TagsRepository::set_meeting_tag(&pool, "m1", Some("bergman")).await.unwrap();
        assert_eq!(meeting_tag(&pool, "m1").await.as_deref(), Some("Bergman"));
        TagsRepository::set_meeting_tag(&pool, "m1", None).await.unwrap();
        assert_eq!(meeting_tag(&pool, "m1").await, None);
    }

    #[tokio::test]
    async fn rename_reaches_meetings_and_rules() {
        let pool = test_pool().await;
        insert_meeting(&pool, "m1").await;
        TagsRepository::set_meeting_tag(&pool, "m1", Some("Roadmap")).await.unwrap();
        let hook = WebhooksRepository::create(&pool, "https://example.com/h", None, &["outcome.created".into()], "metadata_only")
            .await
            .unwrap();
        WebhooksRepository::set_auto_tag(&pool, &hook.id, Some("Roadmap")).await.unwrap();

        TagsRepository::rename(&pool, "roadmap", "Product").await.unwrap();

        assert_eq!(meeting_tag(&pool, "m1").await.as_deref(), Some("Product"));
        let hook = WebhooksRepository::get(&pool, &hook.id).await.unwrap().unwrap();
        assert_eq!(hook.auto_tag.as_deref(), Some("Product"));
    }

    #[tokio::test]
    async fn rename_onto_another_tag_is_refused_but_recasing_is_allowed() {
        let pool = test_pool().await;
        TagsRepository::ensure(&pool, "Roadmap").await.unwrap();
        TagsRepository::ensure(&pool, "Hiring").await.unwrap();
        assert!(matches!(
            TagsRepository::rename(&pool, "Roadmap", "hiring").await,
            Err(TagError::Exists(name)) if name == "Hiring"
        ));
        let recased = TagsRepository::rename(&pool, "Roadmap", "ROADMAP").await.unwrap();
        assert_eq!(recased.name, "ROADMAP");
    }

    #[tokio::test]
    async fn delete_untags_meetings_and_drops_rule_but_keeps_meetings() {
        let pool = test_pool().await;
        insert_meeting(&pool, "m1").await;
        TagsRepository::set_meeting_tag(&pool, "m1", Some("Werkstatt")).await.unwrap();
        let hook = WebhooksRepository::create(&pool, "https://example.com/h", None, &["outcome.created".into()], "metadata_only")
            .await
            .unwrap();
        WebhooksRepository::set_auto_tag(&pool, &hook.id, Some("Werkstatt")).await.unwrap();

        assert!(TagsRepository::delete(&pool, "werkstatt").await.unwrap());

        assert_eq!(meeting_tag(&pool, "m1").await, None);
        let hook = WebhooksRepository::get(&pool, &hook.id).await.unwrap().unwrap();
        assert_eq!(hook.auto_tag, None);
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings").fetch_one(&pool).await.unwrap();
        assert_eq!(count.0, 1);
    }
}
