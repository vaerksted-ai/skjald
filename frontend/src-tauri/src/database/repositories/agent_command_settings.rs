use crate::database::models::AgentCommandSettings;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct AgentCommandSettingsRepository;

impl AgentCommandSettingsRepository {
    pub async fn get(pool: &SqlitePool) -> Result<Option<AgentCommandSettings>, SqlxError> {
        sqlx::query_as::<_, AgentCommandSettings>(
            "SELECT * FROM agent_command_settings WHERE id = '1'",
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn set_enabled(pool: &SqlitePool, enabled: bool) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO agent_command_settings (id, enabled) VALUES ('1', ?)
             ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
        )
        .bind(enabled)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn set_vision_model(pool: &SqlitePool, vision_model: &str) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO agent_command_settings (id, vision_model) VALUES ('1', ?)
             ON CONFLICT(id) DO UPDATE SET vision_model = excluded.vision_model",
        )
        .bind(vision_model)
        .execute(pool)
        .await?;

        Ok(())
    }
}
