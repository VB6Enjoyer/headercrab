//! The library index: the metadata of every file HeaderCrab has read,
//! kept in a SQLite database so you can search across every folder you've
//! opened without opening them again.
//!
//! The files themselves stay the source of truth. The index is refreshed
//! whenever a file is read or saved, files that no longer exist are dropped
//! when a search finds them or their folder is opened, and deleting the
//! database only loses the ability to search folders until they're opened
//! again.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use headercrab_core::{Error, MediaKind, Metadata, Query, Result};
use rusqlite::{params, Connection};

/// Bump when the table layout changes, and migrate in `init`.
const SCHEMA_VERSION: i32 = 1;
/// Separates the items of a list in one column (it can't appear in a tag).
const SEPARATOR: char = '\u{1f}';

fn db_error(err: rusqlite::Error) -> Error {
    Error::Backend(format!("library index: {err}"))
}

/// One file found by a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub metadata: Metadata,
}

/// What a search found.
#[derive(Debug, Default)]
pub struct Found {
    /// The matching files, sorted by path, up to the limit asked for.
    pub hits: Vec<Hit>,
    /// How many files matched, including those past the limit.
    pub matches: usize,
    /// How many files the index holds.
    pub indexed: usize,
}

pub struct Index {
    conn: Connection,
}

/// The key a file is stored under. Windows paths ignore case, so the same
/// file opened as `D:\Pics` and `d:\pics` is one entry.
fn key(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

fn join(items: &[String]) -> String {
    items.join(&SEPARATOR.to_string())
}

fn split(text: &str) -> Vec<String> {
    text.split(SEPARATOR)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

impl Index {
    /// Opens the index at `path`, creating it (and its folder) if needed.
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Index::init(Connection::open(path).map_err(db_error)?)
    }

    /// An index that lives only in memory, for tests.
    pub fn in_memory() -> Result<Index> {
        Index::init(Connection::open_in_memory().map_err(db_error)?)
    }

    fn init(conn: Connection) -> Result<Index> {
        let version: i32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(db_error)?;
        if version > SCHEMA_VERSION {
            return Err(Error::Backend(
                "the library index was made by a newer version of HeaderCrab".into(),
            ));
        }
        if version < 1 {
            conn.execute_batch(
                "CREATE TABLE files (
                     key     TEXT PRIMARY KEY,
                     path    TEXT NOT NULL,
                     folder  TEXT NOT NULL,
                     title   TEXT,
                     subject TEXT,
                     rating  INTEGER NOT NULL,
                     tags    TEXT NOT NULL,
                     comment TEXT,
                     authors TEXT NOT NULL
                 );
                 CREATE INDEX files_folder ON files (folder);",
            )
            .map_err(db_error)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(db_error)?;
        }
        Ok(Index { conn })
    }

    /// Records the metadata of these files, replacing what was there.
    /// Paths that aren't valid Unicode are skipped.
    pub fn update(&mut self, files: &[(PathBuf, Metadata)]) -> Result<()> {
        let tx = self.conn.transaction().map_err(db_error)?;
        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO files
                     (key, path, folder, title, subject, rating, tags, comment, authors)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )
                .map_err(db_error)?;
            for (path, m) in files {
                let (Some(text), Some(folder)) =
                    (path.to_str(), path.parent().and_then(Path::to_str))
                else {
                    continue;
                };
                insert
                    .execute(params![
                        key(text),
                        text,
                        key(folder),
                        m.title,
                        m.subject,
                        m.rating,
                        join(&m.tags),
                        m.comment,
                        join(&m.authors),
                    ])
                    .map_err(db_error)?;
            }
        }
        tx.commit().map_err(db_error)
    }

    /// Forgets these files.
    pub fn remove(&mut self, paths: &[PathBuf]) -> Result<()> {
        let tx = self.conn.transaction().map_err(db_error)?;
        {
            let mut delete = tx
                .prepare_cached("DELETE FROM files WHERE key = ?1")
                .map_err(db_error)?;
            for text in paths.iter().filter_map(|p| p.to_str()) {
                delete.execute([key(text)]).map_err(db_error)?;
            }
        }
        tx.commit().map_err(db_error)
    }

    /// Forgets files in `folder` (and its subfolders, if `recursive`) that
    /// aren't in `present`: they were deleted, moved or renamed. Returns
    /// how many were forgotten.
    pub fn prune_folder(
        &mut self,
        folder: &Path,
        recursive: bool,
        present: &[PathBuf],
    ) -> Result<usize> {
        let Some(folder) = folder.to_str() else {
            return Ok(0);
        };
        let folder = key(folder.trim_end_matches(['/', '\\']));
        let below = format!("{folder}{}", std::path::MAIN_SEPARATOR);
        let present: HashSet<String> = present.iter().filter_map(|p| p.to_str()).map(key).collect();
        let stored: Vec<String> = {
            let mut select = self
                .conn
                .prepare(
                    "SELECT key FROM files
                     WHERE folder = ?1 OR (?3 AND substr(folder, 1, ?4) = ?2)",
                )
                .map_err(db_error)?;
            let rows = select
                .query_map(
                    params![folder, below, recursive, below.chars().count() as i64],
                    |row| row.get::<_, String>(0),
                )
                .map_err(db_error)?;
            rows.collect::<std::result::Result<_, _>>()
                .map_err(db_error)?
        };
        let gone: Vec<PathBuf> = stored
            .into_iter()
            .filter(|k| !present.contains(k))
            .map(PathBuf::from)
            .collect();
        self.remove(&gone)?;
        Ok(gone.len())
    }

    /// How many files the index holds.
    pub fn len(&self) -> Result<usize> {
        self.conn
            .query_row("SELECT count(*) FROM files", [], |row| row.get::<_, i64>(0))
            .map(|n| n as usize)
            .map_err(db_error)
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }

    /// The files matching `query`, at most `limit` of them. Text terms also
    /// match folder names. Matches that no longer exist on disk are
    /// forgotten and left out.
    pub fn search(&mut self, query: &Query, limit: usize) -> Result<Found> {
        let mut found = Found::default();
        let mut missing = Vec::new();
        {
            let mut select = self
                .conn
                .prepare(
                    "SELECT path, title, subject, rating, tags, comment, authors
                     FROM files ORDER BY key",
                )
                .map_err(db_error)?;
            let rows = select
                .query_map([], |row| {
                    let path: String = row.get(0)?;
                    let metadata = Metadata {
                        title: row.get(1)?,
                        subject: row.get(2)?,
                        rating: row.get(3)?,
                        tags: split(&row.get::<_, String>(4)?),
                        comment: row.get(5)?,
                        authors: split(&row.get::<_, String>(6)?),
                    };
                    Ok((PathBuf::from(path), metadata))
                })
                .map_err(db_error)?;
            for row in rows {
                let (path, metadata) = row.map_err(db_error)?;
                found.indexed += 1;
                let Some(kind) = MediaKind::from_path(&path) else {
                    continue;
                };
                if !query.matches(&path.to_string_lossy(), kind, &metadata) {
                    continue;
                }
                if !path.is_file() {
                    missing.push(path);
                    continue;
                }
                found.matches += 1;
                if found.hits.len() < limit {
                    found.hits.push(Hit { path, metadata });
                }
            }
        }
        found.indexed -= missing.len();
        self.remove(&missing)?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A temporary folder with real (empty) files, since searches drop
    /// files that don't exist. Removed on drop.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!(
                "headercrab-index-test-{name}-{}",
                std::process::id()
            ));
            fs::create_dir_all(dir.join("sub")).unwrap();
            Folder(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, b"").unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tagged(tags: &[&str], rating: u8) -> Metadata {
        Metadata {
            title: Some("Some title".into()),
            rating,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            authors: vec!["drawing193".into()],
            ..Default::default()
        }
    }

    fn paths(found: &Found) -> Vec<String> {
        found
            .hits
            .iter()
            .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn finds_files_by_query_and_keeps_their_metadata() {
        let dir = Folder::new("query");
        let mut index = Index::in_memory().unwrap();
        let a = (dir.file("a.jpg"), tagged(&["Smug", "Blue hair"], 4));
        let b = (dir.file("b.mp4"), tagged(&["POV"], 0));
        index.update(&[a.clone(), b.clone()]).unwrap();

        let found = index
            .search(&Query::parse("tag:smug rating>=4"), 10)
            .unwrap();
        assert_eq!(paths(&found), ["a.jpg"]);
        assert_eq!(found.hits[0].metadata, a.1);
        assert_eq!(found.indexed, 2);

        let found = index
            .search(&Query::parse("is:unrated type:mp4"), 10)
            .unwrap();
        assert_eq!(
            found.hits,
            [Hit {
                path: b.0,
                metadata: b.1
            }]
        );

        // Folder names match plain words.
        let folder = dir.0.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(index.search(&Query::parse(&folder), 10).unwrap().matches, 2);

        // The limit caps the hits but not the count.
        let found = index.search(&Query::default(), 1).unwrap();
        assert_eq!((found.hits.len(), found.matches), (1, 2));
    }

    #[test]
    fn updating_replaces_and_missing_files_are_forgotten() {
        let dir = Folder::new("update");
        let mut index = Index::in_memory().unwrap();
        let a = dir.file("a.jpg");
        index.update(&[(a.clone(), tagged(&["Old"], 1))]).unwrap();
        index.update(&[(a.clone(), tagged(&["New"], 5))]).unwrap();
        assert_eq!(index.len().unwrap(), 1);
        assert_eq!(
            index.search(&Query::parse("tag:old"), 10).unwrap().matches,
            0
        );
        assert_eq!(
            index.search(&Query::parse("tag:new"), 10).unwrap().matches,
            1
        );

        fs::remove_file(&a).unwrap();
        assert_eq!(
            index.search(&Query::parse("tag:new"), 10).unwrap().matches,
            0
        );
        assert!(index.is_empty().unwrap());
    }

    #[test]
    fn pruning_a_folder_forgets_files_no_longer_there() {
        let dir = Folder::new("prune");
        let mut index = Index::in_memory().unwrap();
        let kept = dir.file("kept.jpg");
        let gone = dir.file("gone.jpg");
        let nested = dir.file("sub/nested.jpg");
        let m = tagged(&["x"], 0);
        index
            .update(&[(kept.clone(), m.clone()), (gone, m.clone()), (nested, m)])
            .unwrap();

        // Not recursive: the subfolder's file stays.
        assert_eq!(
            index
                .prune_folder(&dir.0, false, std::slice::from_ref(&kept))
                .unwrap(),
            1
        );
        assert_eq!(index.len().unwrap(), 2);
        // Recursive with the subfolder's file missing: it goes too.
        assert_eq!(index.prune_folder(&dir.0, true, &[kept]).unwrap(), 1);
        assert_eq!(index.len().unwrap(), 1);
    }

    #[test]
    fn the_index_is_saved_between_runs() {
        let dir = Folder::new("saved");
        let db = dir.0.join("data").join("index.sqlite");
        let a = dir.file("a.jpg");
        Index::open(&db)
            .unwrap()
            .update(&[(a, tagged(&["Kept"], 3))])
            .unwrap();
        let mut reopened = Index::open(&db).unwrap();
        assert_eq!(
            reopened
                .search(&Query::parse("tag:kept"), 10)
                .unwrap()
                .matches,
            1
        );
    }
}
