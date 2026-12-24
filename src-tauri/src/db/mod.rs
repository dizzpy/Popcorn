//! Opening the SQLite database, plus the queries the app needs.

pub mod join;
pub mod metadata;
mod migrations;
pub mod queries;
pub mod review;

use std::path::Path;

use rusqlite::Connection;

use crate::error::AppResult;

const BACKUP: &str = "popcorn-before-update.db";

pub fn open(path: &Path) -> AppResult<Connection> {
    let conn = Connection::open(path)?;
    if migrations::is_outdated(&conn)? {
        // The library still opens without a backup, on a full disk for example.
        if let Err(error) = back_up(&conn, path) {
            log::warn!("could not back up the library: {error}");
        }
    }
    prepare(conn)
}

/// Keeps a copy from before an update next to the library.
fn back_up(conn: &Connection, path: &Path) -> AppResult<()> {
    let copy = path.with_file_name(BACKUP);
    let unfinished = path.with_file_name(format!("{BACKUP}.part"));
    if unfinished.exists() {
        std::fs::remove_file(&unfinished)?;
    }
    conn.execute("VACUUM INTO ?1", [unfinished.to_string_lossy()])?;
    std::fs::rename(&unfinished, &copy)?;
    Ok(())
}

#[cfg(test)]
pub fn open_in_memory() -> AppResult<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut conn: Connection) -> AppResult<Connection> {
    conn.pragma_update(None, "foreign_keys", true)?;
    // Returns the resulting mode as a row; in-memory databases ignore it.
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    migrations::run(&mut conn)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmdb::refresh::testing::TempDir;

    #[test]
    fn an_older_library_is_backed_up_once() {
        let dir = TempDir::new("backup");
        let path = dir.path().join("popcorn.db");
        let copy = dir.path().join(BACKUP);
        drop(open(&path).unwrap());
        assert!(!copy.exists(), "a new library needs no backup");

        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE joined_titles; DROP TABLE file_answers;
             ALTER TABLE titles DROP COLUMN doubt;
             ALTER TABLE titles DROP COLUMN reviewed;
             ALTER TABLE titles DROP COLUMN matcher;
             PRAGMA user_version = 2;
             INSERT INTO titles (kind, name_key, guessed_title) VALUES ('show', 'dark', 'Dark');",
        )
        .unwrap();
        drop(conn);
        drop(open(&path).unwrap());
        let old = Connection::open(&copy).unwrap();
        let (version, titles): (i64, i64) = old
            .query_row(
                "SELECT user_version, (SELECT COUNT(*) FROM titles) FROM pragma_user_version",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((version, titles), (2, 1));
    }
}
