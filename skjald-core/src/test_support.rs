use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;

/// A migrated, in-memory SQLite pool for a single test. Pinned to exactly one
/// connection: SQLite's `:memory:` database is per-connection, so a pool that
/// could hand out a second connection would silently see an empty database.
pub async fn test_pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("connect to in-memory sqlite db");

    crate::MIGRATOR.run(&pool).await.expect("run migrations against test db");

    pool
}
