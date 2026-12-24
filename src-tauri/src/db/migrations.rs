//! A `user_version` based migration runner. Only ever append to the list.

use rusqlite::Connection;

use crate::error::AppResult;

const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("002_player.sql"),
    include_str!("003_joined_shows.sql"),
    include_str!("004_review.sql"),
];

/// True for a library made by an older version.
pub fn is_outdated(conn: &Connection) -> AppResult<bool> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(current > 0 && usize::try_from(current).unwrap_or(usize::MAX) < MIGRATIONS.len())
}

pub fn run(conn: &mut Connection) -> AppResult<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (index, sql) in MIGRATIONS
        .iter()
        .enumerate()
        .skip(usize::try_from(current).unwrap_or(0))
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(index + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_twice_is_harmless() {
        let mut conn = Connection::open_in_memory().unwrap();
        run(&mut conn).unwrap();
        run(&mut conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(usize::try_from(version).unwrap(), MIGRATIONS.len());
    }

    #[test]
    fn a_library_from_0_2_keeps_its_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO titles (id, kind, name_key, guessed_title)
               VALUES (1, 'show', 'dark', 'Dark');
             INSERT INTO files (id, path, title_id, size, mtime, added_at)
               VALUES (10, '/m/dark.mkv', 1, 5, 0, 1);
             INSERT INTO progress (file_id, position, watched, updated_at)
               VALUES (10, 120, 0, 1);",
        )
        .unwrap();
        run(&mut conn).unwrap();
        let position: f64 = conn
            .query_row(
                "SELECT position FROM progress WHERE file_id = 10",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!((position - 120.0).abs() < f64::EPSILON);
    }

    #[test]
    fn player_choices_go_with_their_title() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO titles (id, kind, name_key, guessed_title)
               VALUES (1, 'show', 'dark', 'Dark');
             INSERT INTO files (id, path, title_id, size, mtime, added_at)
               VALUES (10, '/m/dark.mkv', 1, 5, 0, 1);
             INSERT INTO title_tracks (title_id, sub_mode) VALUES (1, 'off');
             INSERT INTO file_playback (file_id, sub_delay) VALUES (10, 0.5);
             INSERT INTO season_markers (title_id, season, intro_end) VALUES (1, 1, 90);
             DELETE FROM titles;",
        )
        .unwrap();
        let left: i64 = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM title_tracks)
                      + (SELECT COUNT(*) FROM file_playback)
                      + (SELECT COUNT(*) FROM season_markers)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }
}
