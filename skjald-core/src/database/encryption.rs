//! App-level encryption of the SQLite database (SQLCipher), behind the cargo feature `encryption`.
//!
//! Off by default and not wired into any host yet: `open_database` is still plain SQLite. This module is
//! the part that can be built and tested without a device: key type, state detection, a verified,
//! resumable plaintext -> encrypted migration, and an open that fails cleanly on a wrong or missing key.
//! The hosts supply the key custody (Keychain / Keystore / Credential Manager) through [`KeyStore`].
//! Design, blockers and the rollout plan: `docs/ENCRYPTION.md`.
//!
//! Rules this code keeps:
//! - The original database is never modified or removed except by the final atomic rename of a fully
//!   verified encrypted copy over it. A byte-verified copy of the plaintext is kept next to it
//!   (`<db>.pre-encryption.bak`) until the host calls [`discard_backup`].
//! - A key is generated and stored (and read back) **before** any file is touched.
//! - An encrypted database with no key is [`EncryptionError::KeyMissing`]; a new key is never made for it.
//! - The caller must hold no other connection to the database while migrating.

use std::fmt;
use std::path::{Path, PathBuf};

use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{ConnectOptions, Connection, Row, SqliteConnection, SqlitePool};
use zeroize::{Zeroize, Zeroizing};

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// 256-bit database key. Used as a raw SQLCipher key (`x'<64 hex>'`), which skips the passphrase KDF.
pub struct DbKey([u8; 32]);

impl DbKey {
    pub fn generate() -> Self {
        let mut k = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k);
        DbKey(k)
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        DbKey(b)
    }
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
    fn hex(&self) -> Zeroizing<String> {
        Zeroizing::new(hex::encode(self.0))
    }
    /// The value for `PRAGMA key = ...`, quoted.
    fn pragma_value(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("\"x'{}'\"", self.hex().as_str()))
    }
    /// A recovery code the person can write down: 64 hex digits in 8 groups of 8.
    pub fn recovery_code(&self) -> Zeroizing<String> {
        let h = self.hex();
        Zeroizing::new(h.as_bytes().chunks(8).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("-"))
    }
    pub fn from_recovery_code(code: &str) -> Option<Self> {
        let cleaned: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        let bytes = hex::decode(cleaned).ok()?;
        let arr: [u8; 32] = bytes.try_into().ok()?;
        Some(DbKey(arr))
    }
}
impl Drop for DbKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl fmt::Debug for DbKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DbKey(..)")
    }
}

/// Where the key lives. The host implements it over the Keychain (iOS/macOS, `AfterFirstUnlock`, not
/// synced), Credential Manager (Windows) or Secret Service (Linux). `store` must be durable when it returns.
pub trait KeyStore: Send + Sync {
    fn load(&self) -> Result<Option<DbKey>, String>;
    fn store(&self, key: &DbKey) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum DbState {
    Missing,
    Plaintext,
    /// Not a plaintext SQLite header (an empty file counts as Missing). Could also be corrupt.
    Encrypted,
}

#[derive(Debug)]
pub enum EncryptionError {
    /// The file is encrypted and the key store has no key. Never answered by making a new key.
    KeyMissing,
    /// A key was given but does not open the file (wrong key, or not an encrypted database).
    WrongKey,
    KeyStore(String),
    Io(std::io::Error),
    Sql(sqlx::Error),
    /// The encrypted copy did not match the original; nothing was changed.
    Verify(String),
}
impl fmt::Display for EncryptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyMissing => write!(f, "the database is encrypted and its key is not available"),
            Self::WrongKey => write!(f, "the key does not open the database"),
            Self::KeyStore(e) => write!(f, "key store: {e}"),
            Self::Io(e) => write!(f, "io: {e}"),
            Self::Sql(e) => write!(f, "database: {e}"),
            Self::Verify(e) => write!(f, "verification failed: {e}"),
        }
    }
}
impl std::error::Error for EncryptionError {}
impl From<std::io::Error> for EncryptionError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<sqlx::Error> for EncryptionError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sql(e)
    }
}

#[derive(Debug)]
pub struct MigrationReport {
    pub backup_path: PathBuf,
    /// (table, rows) as counted in the original and found in the encrypted copy.
    pub tables: Vec<(String, i64)>,
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}
pub fn backup_path(db: &Path) -> PathBuf {
    sibling(db, ".pre-encryption.bak")
}
fn temp_path(db: &Path) -> PathBuf {
    sibling(db, ".encrypting")
}

/// Reads the first 16 bytes. Plaintext databases start with the SQLite magic; SQLCipher files are random.
pub fn db_state(path: &Path) -> Result<DbState, std::io::Error> {
    use std::io::Read;
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DbState::Missing),
        Err(e) => return Err(e),
    };
    let mut head = [0u8; 16];
    let mut n = 0;
    while n < 16 {
        let r = f.read(&mut head[n..])?;
        if r == 0 {
            break;
        }
        n += r;
    }
    Ok(if n == 0 {
        DbState::Missing
    } else if n == 16 && &head == SQLITE_HEADER {
        DbState::Plaintext
    } else {
        DbState::Encrypted
    })
}

fn keyed_options(path: &Path, key: Option<&DbKey>, create: bool) -> SqliteConnectOptions {
    let mut o = SqliteConnectOptions::new().filename(path).create_if_missing(create);
    if let Some(k) = key {
        o = o.pragma("key", k.pragma_value().as_str().to_owned());
    }
    o
}

/// Opens (creating if missing) the encrypted database and brings the schema up to date. A file the key
/// does not open is `WrongKey`; nothing is written in that case.
pub async fn open_encrypted(path: &Path, key: &DbKey) -> Result<SqlitePool, EncryptionError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pool = SqlitePoolOptions::new()
        .connect_with(keyed_options(path, Some(key), true))
        .await
        .map_err(map_open_error)?;
    // The first read decrypts page 1; a wrong key fails here, before migrations can write anything.
    if let Err(e) = sqlx::query("SELECT count(*) FROM sqlite_master").fetch_one(&pool).await {
        pool.close().await;
        return Err(map_open_error(e));
    }
    crate::MIGRATOR.run(&pool).await.map_err(|e| EncryptionError::Sql(e.into()))?;
    Ok(pool)
}

fn map_open_error(e: sqlx::Error) -> EncryptionError {
    let msg = e.to_string().to_lowercase();
    if msg.contains("not a database") || msg.contains("file is encrypted") || msg.contains("code: 26") {
        EncryptionError::WrongKey
    } else {
        EncryptionError::Sql(e)
    }
}

/// The one entry point a host calls instead of `open_database` when encryption is on.
pub async fn open_with_store(path: &Path, store: &dyn KeyStore) -> Result<SqlitePool, EncryptionError> {
    let existing = store.load().map_err(EncryptionError::KeyStore)?;
    match db_state(path)? {
        DbState::Encrypted => {
            let key = existing.ok_or(EncryptionError::KeyMissing)?;
            open_encrypted(path, &key).await
        }
        state => {
            let key = match existing {
                Some(k) => k,
                None => {
                    let k = DbKey::generate();
                    store.store(&k).map_err(EncryptionError::KeyStore)?;
                    // Read it back: if the store lies, stop before any file changes.
                    match store.load().map_err(EncryptionError::KeyStore)? {
                        Some(b) if b.as_bytes() == k.as_bytes() => {}
                        _ => return Err(EncryptionError::KeyStore("the key did not read back".into())),
                    }
                    k
                }
            };
            if state == DbState::Plaintext {
                migrate_plaintext(path, &key).await?;
            }
            open_encrypted(path, &key).await
        }
    }
}

async fn user_tables(conn: &mut SqliteConnection, schema: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT name FROM {schema}.sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    ))
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.iter().map(|r| r.get::<String, _>(0)).collect())
}

async fn counts(conn: &mut SqliteConnection, schema: &str) -> Result<Vec<(String, i64)>, sqlx::Error> {
    let mut out = Vec::new();
    for t in user_tables(conn, schema).await? {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {schema}.\"{}\"", t.replace('"', "\"\"")))
            .fetch_one(&mut *conn)
            .await?;
        out.push((t, n));
    }
    Ok(out)
}

fn sha256_file(p: &Path) -> Result<[u8; 32], std::io::Error> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

fn sync_file(p: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().read(true).write(true).open(p)?.sync_all()
}

/// Converts the plaintext database at `path` into an encrypted one in place.
///
/// Steps (each failure leaves `path` as the untouched plaintext original, and a rerun starts over):
/// 1. drop any half-made `.encrypting` file from an earlier run; checkpoint the WAL into the main file;
/// 2. copy the original to `.pre-encryption.bak` and verify the copy by SHA-256;
/// 3. `sqlcipher_export` into `.encrypting`, fsync it;
/// 4. open it with the key and compare `integrity_check`, `user_version` and every table's row count;
/// 5. remove stale `-wal`/`-shm` and rename `.encrypting` over `path` (one atomic rename).
/// A crash before step 5 leaves the plaintext original; a crash after it leaves the verified encrypted file.
pub async fn migrate_plaintext(path: &Path, key: &DbKey) -> Result<MigrationReport, EncryptionError> {
    if db_state(path)? != DbState::Plaintext {
        return Err(EncryptionError::Verify("the file is not a plaintext database".into()));
    }
    let tmp = temp_path(path);
    let bak = backup_path(path);
    let _ = std::fs::remove_file(&tmp);

    // 1. Checkpoint, and read the original's shape.
    // create_if_missing is on only because ATTACH inherits the open flags and must create `.encrypting`;
    // the original exists (checked above), so this never creates it.
    let mut src = keyed_options(path, None, true).connect().await?;
    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").fetch_all(&mut src).await?;
    let before = counts(&mut src, "main").await?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(&mut src).await?;

    // 2. Backup, verified byte for byte (the database is checkpointed, so the main file is complete).
    std::fs::copy(path, &bak)?;
    sync_file(&bak)?;
    if sha256_file(path)? != sha256_file(&bak)? {
        let _ = std::fs::remove_file(&bak);
        return Err(EncryptionError::Verify("the backup copy differs from the original".into()));
    }

    // 3. Export.
    let tmp_sql = tmp.to_string_lossy().replace('\'', "''");
    sqlx::query(&format!("ATTACH DATABASE '{tmp_sql}' AS enc KEY {}", key.pragma_value().as_str()))
        .execute(&mut src)
        .await?;
    sqlx::query("SELECT sqlcipher_export('enc')").fetch_all(&mut src).await?;
    sqlx::query(&format!("PRAGMA enc.user_version = {version}")).execute(&mut src).await?;
    sqlx::query("DETACH DATABASE enc").execute(&mut src).await?;
    src.close().await?;
    sync_file(&tmp)?;

    // 4. Verify the encrypted copy from a fresh connection with the key.
    let verified = verify_encrypted(&tmp, key, &before, version).await;
    if let Err(e) = verified {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    // 5. Swap.
    let _ = std::fs::remove_file(sibling(path, "-wal"));
    let _ = std::fs::remove_file(sibling(path, "-shm"));
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        // Make the rename durable where the platform allows opening a directory.
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(MigrationReport { backup_path: bak, tables: before })
}

async fn verify_encrypted(
    tmp: &Path,
    key: &DbKey,
    expect: &[(String, i64)],
    version: i64,
) -> Result<(), EncryptionError> {
    let mut c = keyed_options(tmp, Some(key), false).connect().await.map_err(map_open_error)?;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&mut c).await.map_err(map_open_error)?;
    if integrity != "ok" {
        return Err(EncryptionError::Verify(format!("integrity_check: {integrity}")));
    }
    let v: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(&mut c).await?;
    if v != version {
        return Err(EncryptionError::Verify(format!("user_version {v} != {version}")));
    }
    let got = counts(&mut c, "main").await?;
    c.close().await?;
    if got != expect {
        return Err(EncryptionError::Verify("table row counts differ".into()));
    }
    Ok(())
}

/// Overwrites the plaintext backup with zeros and removes it. The host calls this after the encrypted
/// database has opened and been used successfully (e.g. at the next launch). A zero overwrite is best
/// effort on SSD/APFS (copy-on-write); it still removes the readable file.
pub fn discard_backup(db: &Path) -> std::io::Result<()> {
    let bak = backup_path(db);
    let len = match std::fs::metadata(&bak) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).open(&bak)?;
        let zeros = vec![0u8; 1 << 16];
        let mut left = len;
        while left > 0 {
            let n = left.min(zeros.len() as u64) as usize;
            f.write_all(&zeros[..n])?;
            left -= n as u64;
        }
        f.sync_all()?;
    }
    std::fs::remove_file(bak)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemStore(Mutex<Option<[u8; 32]>>);
    impl KeyStore for MemStore {
        fn load(&self) -> Result<Option<DbKey>, String> {
            Ok(self.0.lock().unwrap().map(DbKey::from_bytes))
        }
        fn store(&self, k: &DbKey) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(*k.as_bytes());
            Ok(())
        }
    }

    /// A migrated plaintext database with a few rows, closed.
    async fn plaintext_db(dir: &Path) -> PathBuf {
        let path = dir.join("db.sqlite");
        let pool = crate::database::open_database(&path).await.unwrap();
        for i in 0..5 {
            sqlx::query(
                "INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, '2026-01-01', '2026-01-01')",
            )
            .bind(format!("m{i}"))
            .bind(format!("secret title {i}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        pool.close().await;
        path
    }

    async fn meeting_count(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM meetings").fetch_one(pool).await.unwrap()
    }

    #[tokio::test]
    async fn plaintext_is_migrated_and_data_is_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        assert_eq!(db_state(&path).unwrap(), DbState::Plaintext);
        let original = std::fs::read(&path).unwrap();
        assert!(original.windows(12).any(|w| w == b"secret title"));

        let key = DbKey::generate();
        let report = migrate_plaintext(&path, &key).await.unwrap();
        assert!(report.tables.iter().any(|(t, n)| t == "meetings" && *n == 5));

        // Encrypted on disk: no header, no readable content.
        assert_eq!(db_state(&path).unwrap(), DbState::Encrypted);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(12).any(|w| w == b"secret title"));
        // The backup is the byte-identical original.
        assert_eq!(std::fs::read(&report.backup_path).unwrap(), original);
        assert!(!temp_path(&path).exists());

        let pool = open_encrypted(&path, &key).await.unwrap();
        assert_eq!(meeting_count(&pool).await, 5);
        let t: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id='m3'").fetch_one(&pool).await.unwrap();
        assert_eq!(t, "secret title 3");
        // Writes work and the schema is current (opening ran the migrator without re-applying).
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('x','y','2026','2026')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        discard_backup(&path).unwrap();
        assert!(!report.backup_path.exists());
    }

    #[tokio::test]
    async fn wrong_key_fails_cleanly_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        let key = DbKey::generate();
        migrate_plaintext(&path, &key).await.unwrap();
        let before = std::fs::read(&path).unwrap();

        let wrong = DbKey::generate();
        assert!(matches!(open_encrypted(&path, &wrong).await, Err(EncryptionError::WrongKey)));
        assert_eq!(std::fs::read(&path).unwrap(), before, "a wrong key must not write");
        // The right key still works afterwards.
        let pool = open_encrypted(&path, &key).await.unwrap();
        assert_eq!(meeting_count(&pool).await, 5);
    }

    #[tokio::test]
    async fn plain_open_of_an_encrypted_file_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        migrate_plaintext(&path, &DbKey::generate()).await.unwrap();
        assert!(crate::database::open_database(&path).await.is_err());
    }

    #[tokio::test]
    async fn lost_key_is_an_error_not_a_new_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        let store = MemStore::default();
        drop(open_with_store(&path, &store).await.unwrap()); // migrates, makes a key
        assert!(store.load().unwrap().is_some());
        *store.0.lock().unwrap() = None; // Keychain reset
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(open_with_store(&path, &store).await, Err(EncryptionError::KeyMissing)));
        assert!(store.load().unwrap().is_none(), "no replacement key may be created");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // The verified plaintext backup is still there to restore from.
        assert!(backup_path(&path).exists());
    }

    #[tokio::test]
    async fn open_with_store_migrates_then_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        let store = MemStore::default();
        let pool = open_with_store(&path, &store).await.unwrap();
        assert_eq!(meeting_count(&pool).await, 5);
        pool.close().await;
        assert_eq!(db_state(&path).unwrap(), DbState::Encrypted);
        let pool = open_with_store(&path, &store).await.unwrap();
        assert_eq!(meeting_count(&pool).await, 5);
    }

    #[tokio::test]
    async fn fresh_install_is_created_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.sqlite");
        let store = MemStore::default();
        let pool = open_with_store(&path, &store).await.unwrap();
        assert_eq!(meeting_count(&pool).await, 0);
        pool.close().await;
        assert_eq!(db_state(&path).unwrap(), DbState::Encrypted);
    }

    #[tokio::test]
    async fn interrupted_run_leaves_the_original_and_a_rerun_completes() {
        let dir = tempfile::tempdir().unwrap();
        let path = plaintext_db(dir.path()).await;
        let original = std::fs::read(&path).unwrap();
        // A crash mid-export: garbage .encrypting and an old backup are left beside an intact original.
        std::fs::write(temp_path(&path), b"half written").unwrap();
        std::fs::write(backup_path(&path), b"stale").unwrap();
        assert_eq!(db_state(&path).unwrap(), DbState::Plaintext);
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let key = DbKey::generate();
        let report = migrate_plaintext(&path, &key).await.unwrap();
        assert_eq!(std::fs::read(&report.backup_path).unwrap(), original);
        assert_eq!(meeting_count(&open_encrypted(&path, &key).await.unwrap()).await, 5);
    }

    #[tokio::test]
    async fn wal_content_is_carried_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let pool = crate::database::open_database(&path).await.unwrap();
        sqlx::query("PRAGMA journal_mode = WAL").fetch_all(&pool).await.unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('w','in the wal','2026','2026')")
            .execute(&pool)
            .await
            .unwrap();
        // Not closed: the row may still be in the -wal file.
        let key = DbKey::generate();
        migrate_plaintext(&path, &key).await.unwrap();
        drop(pool);
        let p = open_encrypted(&path, &key).await.unwrap();
        let t: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id='w'").fetch_one(&p).await.unwrap();
        assert_eq!(t, "in the wal");
    }

    #[test]
    fn recovery_code_round_trips() {
        let k = DbKey::generate();
        let code = k.recovery_code();
        assert_eq!(code.len(), 64 + 7);
        let back = DbKey::from_recovery_code(&code).unwrap();
        assert_eq!(back.as_bytes(), k.as_bytes());
        assert!(DbKey::from_recovery_code("nope").is_none());
    }
}
