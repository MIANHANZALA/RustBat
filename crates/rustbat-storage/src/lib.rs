//! Local persistence and versioned database migrations for `RustBat`.
//!
//! All document metadata stays in the user's local `redb` database. PDF bytes
//! are never copied into the library database; records refer to filesystem paths.

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

const SCHEMA_VERSION: u64 = 1;
const META: TableDefinition<&str, u64> = TableDefinition::new("meta");
const RECENTS: TableDefinition<&str, &[u8]> = TableDefinition::new("recents");
const STARRED: TableDefinition<&str, &[u8]> = TableDefinition::new("starred");
const COLLECTIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("collections");
const READING_STATE: TableDefinition<&str, &[u8]> = TableDefinition::new("reading_state");
const BOOKMARKS: TableDefinition<&str, &[u8]> = TableDefinition::new("bookmarks");
const SIGNATURES: TableDefinition<&str, &[u8]> = TableDefinition::new("signatures");
const SESSIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("sessions");
const THUMBNAILS: TableDefinition<&str, &[u8]> = TableDefinition::new("thumbnails");
const RECOVERY: TableDefinition<&str, &[u8]> = TableDefinition::new("recovery_snapshots");

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database open error: {0}")]
    Open(#[from] redb::DatabaseError),
    #[error("database error: {0}")]
    Database(#[from] redb::Error),
    #[error("database storage error: {0}")]
    Backend(#[from] redb::StorageError),
    #[error("database transaction error: {0}")]
    Transaction(#[from] redb::TransactionError),
    #[error("database table error: {0}")]
    Table(#[from] redb::TableError),
    #[error("database commit error: {0}")]
    Commit(#[from] redb::CommitError),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("record encoding error: {0}")]
    Encoding(String),
    #[error("unsupported database schema version {found}; this build supports through {supported}")]
    NewerSchema { found: u64, supported: u64 },
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// Persistent document metadata used by the home library.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentRecord {
    pub path: String,
    pub display_name: String,
    pub last_opened_unix_ms: u64,
    pub open_count: u64,
}

impl DocumentRecord {
    pub fn new(path: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            display_name: display_name.into(),
            last_opened_unix_ms: now_ms(),
            open_count: 1,
        }
    }
}

/// A named user collection. Item paths are stored in insertion order.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub document_paths: Vec<String>,
}

/// Bookmarked page metadata for a document.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub id: String,
    pub page: u32,
    pub label: String,
}

/// Current reading position, zoom and scroll state for one document.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReadingState {
    pub page: u32,
    pub zoom: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
}

/// Documents and active position to reopen after an application restart.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionState {
    pub document_paths: Vec<String>,
    pub active_document: usize,
}

/// A crash recovery copy of a document and the metadata needed to restore it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub doc_id: String,
    pub original_path: String,
    pub updated_at_epoch_s: u64,
    pub byte_len: u64,
    /// PDF contents saved with this recovery snapshot.
    pub pdf_bytes: Vec<u8>,
}

/// Open and migrate the database at `path`. Parent directories are created.
pub fn open(path: impl AsRef<Path>) -> Result<Storage> {
    let path = path.as_ref();
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|source| StorageError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let db = Database::create(path)?;
    migrate(&db)?;
    Ok(Storage { db })
}

/// Handle to `RustBat`'s local library database.
pub struct Storage {
    db: Database,
}

impl Storage {
    pub fn schema_version(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(META)?;
        Ok(table.get("schema_version")?.map_or(0, |v| v.value()))
    }

    /// Record a successful document open, moving it to the front of recent files.
    pub fn record_open(&self, path: &str, display_name: &str) -> Result<DocumentRecord> {
        let write = self.db.begin_write()?;
        let record = {
            let mut table = write.open_table(RECENTS)?;
            let count = table
                .get(path)?
                .map(|v| decode::<DocumentRecord>(v.value()).map(|r| r.open_count))
                .transpose()?
                .unwrap_or(0);
            let record = DocumentRecord {
                path: path.into(),
                display_name: display_name.into(),
                last_opened_unix_ms: now_ms(),
                open_count: count.saturating_add(1),
            };
            table.insert(path, encode(&record)?.as_slice())?;
            record
        };
        write.commit()?;
        Ok(record)
    }

    pub fn recents(&self, limit: usize) -> Result<Vec<DocumentRecord>> {
        let read = self.db.begin_read()?;
        let table = read.open_table(RECENTS)?;
        let mut records = table
            .iter()?
            .map(|entry| decode::<DocumentRecord>(entry?.1.value()))
            .collect::<Result<Vec<_>>>()?;
        records.sort_by(|a, b| {
            b.last_opened_unix_ms
                .cmp(&a.last_opened_unix_ms)
                .then_with(|| a.path.cmp(&b.path))
        });
        records.truncate(limit);
        Ok(records)
    }

    pub fn remove_recent(&self, path: &str) -> Result<bool> {
        let write = self.db.begin_write()?;
        let removed = write.open_table(RECENTS)?.remove(path)?.is_some();
        write.commit()?;
        Ok(removed)
    }

    pub fn set_starred(&self, path: &str, starred: bool) -> Result<()> {
        let write = self.db.begin_write()?;
        let mut table = write.open_table(STARRED)?;
        if starred {
            table.insert(path, b"1".as_slice())?;
        } else {
            table.remove(path)?;
        }
        drop(table);
        write.commit()?;
        Ok(())
    }

    pub fn is_starred(&self, path: &str) -> Result<bool> {
        let read = self.db.begin_read()?;
        Ok(read.open_table(STARRED)?.get(path)?.is_some())
    }

    pub fn save_collection(&self, collection: &Collection) -> Result<()> {
        put_json(&self.db, COLLECTIONS, &collection.id, collection)
    }
    pub fn collections(&self) -> Result<Vec<Collection>> {
        list_json(&self.db, COLLECTIONS)
    }
    pub fn save_reading_state(&self, path: &str, state: &ReadingState) -> Result<()> {
        put_json(&self.db, READING_STATE, path, state)
    }
    pub fn reading_state(&self, path: &str) -> Result<Option<ReadingState>> {
        get_json(&self.db, READING_STATE, path)
    }
    pub fn save_bookmarks(&self, path: &str, bookmarks: &[Bookmark]) -> Result<()> {
        put_json(&self.db, BOOKMARKS, path, bookmarks)
    }
    pub fn bookmarks(&self, path: &str) -> Result<Vec<Bookmark>> {
        Ok(get_json(&self.db, BOOKMARKS, path)?.unwrap_or_default())
    }
    pub fn save_signature(&self, id: &str, signature: &[u8]) -> Result<()> {
        put_bytes(&self.db, SIGNATURES, id, signature)
    }
    pub fn signature(&self, id: &str) -> Result<Option<Vec<u8>>> {
        get_bytes(&self.db, SIGNATURES, id)
    }
    pub fn save_session(&self, id: &str, session: &[u8]) -> Result<()> {
        put_bytes(&self.db, SESSIONS, id, session)
    }
    pub fn session(&self, id: &str) -> Result<Option<Vec<u8>>> {
        get_bytes(&self.db, SESSIONS, id)
    }
    pub fn save_session_state(&self, state: &SessionState) -> Result<()> {
        put_json(&self.db, SESSIONS, "workspace", state)
    }
    pub fn session_state(&self) -> Result<Option<SessionState>> {
        get_json(&self.db, SESSIONS, "workspace")
    }
    pub fn save_thumbnail(&self, key: &str, thumbnail: &[u8]) -> Result<()> {
        put_bytes(&self.db, THUMBNAILS, key, thumbnail)
    }
    pub fn thumbnail(&self, key: &str) -> Result<Option<Vec<u8>>> {
        get_bytes(&self.db, THUMBNAILS, key)
    }

    /// Save a complete recovery copy of a PDF under its document identifier.
    pub fn save_recovery_snapshot(
        &self,
        doc_id: &str,
        original_path: &str,
        pdf_bytes: &[u8],
    ) -> Result<RecoverySnapshot> {
        let snapshot = RecoverySnapshot {
            doc_id: doc_id.into(),
            original_path: original_path.into(),
            updated_at_epoch_s: now_s(),
            byte_len: u64::try_from(pdf_bytes.len()).unwrap_or(u64::MAX),
            pdf_bytes: pdf_bytes.to_vec(),
        };
        put_json(&self.db, RECOVERY, doc_id, &snapshot)?;
        Ok(snapshot)
    }

    pub fn load_recovery_snapshot(&self, doc_id: &str) -> Result<Option<RecoverySnapshot>> {
        get_json(&self.db, RECOVERY, doc_id)
    }

    pub fn list_recovery_snapshots(&self) -> Result<Vec<RecoverySnapshot>> {
        list_json(&self.db, RECOVERY)
    }

    pub fn remove_recovery_snapshot(&self, doc_id: &str) -> Result<bool> {
        let write = self.db.begin_write()?;
        let removed = write.open_table(RECOVERY)?.remove(doc_id)?.is_some();
        write.commit()?;
        Ok(removed)
    }
}

fn migrate(db: &Database) -> Result<()> {
    let read = db.begin_read()?;
    let version = match read.open_table(META) {
        Ok(table) => table.get("schema_version")?.map_or(0, |v| v.value()),
        Err(redb::TableError::TableDoesNotExist(_)) => 0,
        Err(err) => return Err(err.into()),
    };
    drop(read);
    if version > SCHEMA_VERSION {
        return Err(StorageError::NewerSchema {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    if version < 1 {
        let write = db.begin_write()?;
        {
            let _ = write.open_table(RECENTS)?;
        }
        {
            let _ = write.open_table(STARRED)?;
        }
        {
            let _ = write.open_table(COLLECTIONS)?;
        }
        {
            let _ = write.open_table(READING_STATE)?;
        }
        {
            let _ = write.open_table(BOOKMARKS)?;
        }
        {
            let _ = write.open_table(SIGNATURES)?;
        }
        {
            let _ = write.open_table(SESSIONS)?;
        }
        {
            let _ = write.open_table(THUMBNAILS)?;
        }
        write.open_table(META)?.insert("schema_version", 1)?;
        write.commit()?;
    }
    Ok(())
}

fn put_json<T: Serialize + ?Sized>(
    db: &Database,
    definition: TableDefinition<&str, &[u8]>,
    key: &str,
    value: &T,
) -> Result<()> {
    put_bytes(db, definition, key, &encode(value)?)
}
fn get_json<T: for<'de> Deserialize<'de>>(
    db: &Database,
    definition: TableDefinition<&str, &[u8]>,
    key: &str,
) -> Result<Option<T>> {
    get_bytes(db, definition, key)?
        .map(|bytes| decode(&bytes))
        .transpose()
}
fn put_bytes(
    db: &Database,
    definition: TableDefinition<&str, &[u8]>,
    key: &str,
    value: &[u8],
) -> Result<()> {
    let write = db.begin_write()?;
    write.open_table(definition)?.insert(key, value)?;
    write.commit()?;
    Ok(())
}
fn get_bytes(
    db: &Database,
    definition: TableDefinition<&str, &[u8]>,
    key: &str,
) -> Result<Option<Vec<u8>>> {
    let read = db.begin_read()?;
    Ok(read
        .open_table(definition)?
        .get(key)?
        .map(|v| v.value().to_vec()))
}
fn list_json<T: for<'de> Deserialize<'de>>(
    db: &Database,
    definition: TableDefinition<&str, &[u8]>,
) -> Result<Vec<T>> {
    let read = db.begin_read()?;
    read.open_table(definition)?
        .iter()?
        .map(|row| decode(row?.1.value()))
        .collect()
}
fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|e| StorageError::Encoding(e.to_string()))
}
fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| StorageError::Encoding(e.to_string()))
}
fn now_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(u64::MAX)
}
fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp_db(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "rustbat-storage-{}-{label}.redb",
            std::process::id()
        ))
    }

    #[test]
    fn migrates_and_round_trips_library_records() {
        let path = temp_db("roundtrip");
        let _ = std::fs::remove_file(&path);
        let db = open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let a = db.record_open("C:/docs/a.pdf", "a.pdf").unwrap();
        let b = db.record_open("C:/docs/a.pdf", "A").unwrap();
        assert_eq!(b.open_count, a.open_count + 1);
        assert_eq!(db.recents(10).unwrap()[0].display_name, "A");
        db.set_starred("C:/docs/a.pdf", true).unwrap();
        assert!(db.is_starred("C:/docs/a.pdf").unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn stores_collections_positions_and_bookmarks() {
        let path = temp_db("state");
        let _ = std::fs::remove_file(&path);
        let db = open(&path).unwrap();
        let collection = Collection {
            id: "work".into(),
            name: "Work".into(),
            document_paths: vec!["a.pdf".into()],
        };
        db.save_collection(&collection).unwrap();
        assert_eq!(db.collections().unwrap(), vec![collection]);
        let state = ReadingState {
            page: 4,
            zoom: 1.25,
            scroll_x: 0.0,
            scroll_y: 80.0,
        };
        db.save_reading_state("a.pdf", &state).unwrap();
        assert_eq!(db.reading_state("a.pdf").unwrap(), Some(state));
        let marks = vec![Bookmark {
            id: "m1".into(),
            page: 4,
            label: "Review".into(),
        }];
        db.save_bookmarks("a.pdf", &marks).unwrap();
        assert_eq!(db.bookmarks("a.pdf").unwrap(), marks);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn recovery_snapshot_save_list_load_remove_round_trip() {
        let path = temp_db("recovery");
        let _ = std::fs::remove_file(&path);
        let db = open(&path).unwrap();
        let bytes = b"%PDF-1.7 recovery contents";
        let saved = db
            .save_recovery_snapshot("doc-1", "C:/docs/original.pdf", bytes)
            .unwrap();
        assert_eq!(saved.doc_id, "doc-1");
        assert_eq!(saved.original_path, "C:/docs/original.pdf");
        assert_eq!(saved.byte_len, bytes.len() as u64);
        assert_eq!(saved.pdf_bytes, bytes);
        assert_eq!(
            db.load_recovery_snapshot("doc-1").unwrap(),
            Some(saved.clone())
        );
        assert_eq!(db.list_recovery_snapshots().unwrap(), vec![saved]);
        assert!(db.remove_recovery_snapshot("doc-1").unwrap());
        assert!(!db.remove_recovery_snapshot("doc-1").unwrap());
        assert_eq!(db.load_recovery_snapshot("doc-1").unwrap(), None);
        let _ = std::fs::remove_file(path);
    }
}
