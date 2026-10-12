use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;

/// Opens the database at `path`, creating it (and its folder) if missing, and brings the
/// schema up to date. A host that has no Tauri `DatabaseManager` (the Swift app) starts here.
pub async fn open_database(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(sqlx::Error::Io)?;
    }
    let options = SqliteConnectOptions::new().filename(path).create_if_missing(true);
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    crate::MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn creates_the_folder_and_migrates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("db.sqlite");
        let pool = open_database(&path).await.unwrap();
        assert!(path.exists());
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn opening_twice_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        open_database(&path).await.unwrap();
        open_database(&path).await.unwrap();
    }
}
