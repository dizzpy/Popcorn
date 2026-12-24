use std::path::PathBuf;

use rusqlite::Connection;

use crate::db::{self, join::join_same_titles};
use crate::library::scan::{apply, FoundFile, ScanSummary, Walk};

/// A library whose files exist only on paper.
struct Library(Connection);

impl Library {
    /// `old` lists what an older version had stored: title id, name key, paths.
    fn new(old: &[(i64, &str, &[&str])]) -> Self {
        let conn = db::open_in_memory().unwrap();
        for (id, key, paths) in old {
            conn.execute(
                "INSERT INTO titles (id, kind, name_key, guessed_title, fetched_at)
                 VALUES (?1, 'show', ?2, ?2, 50)",
                (id, key),
            )
            .unwrap();
            for path in *paths {
                conn.execute(
                    "INSERT INTO files (path, title_id, season, episode, size, mtime, added_at)
                     VALUES (?1, ?2, substr(?1, instr(?1, '.S0') + 2, 2) + 0,
                             substr(?1, instr(?1, '.S0') + 5, 2) + 0, 5, 7, 1)",
                    (path, id),
                )
                .unwrap();
            }
        }
        Self(conn)
    }

    fn run(&self, sql: &str) {
        self.0.execute_batch(sql).unwrap();
    }

    fn matched(&self, id: i64, tmdb_id: i64, year: i64) {
        self.0
            .execute(
                "UPDATE titles SET tmdb_id = ?2,
                   metadata_json = json_object('title', 'T' || ?2, 'year', ?3) WHERE id = ?1",
                (id, tmdb_id, year),
            )
            .unwrap();
    }

    fn scan(&mut self, paths: &[&str]) -> ScanSummary {
        let mut walk = Walk::default();
        for path in paths {
            walk.files.push(FoundFile {
                path: (*path).to_string(),
                parse_path: PathBuf::from(path),
                size: 5,
                mtime: 7,
            });
        }
        apply(&mut self.0, walk, 100).unwrap()
    }

    fn text(&self, sql: &str) -> String {
        self.0
            .query_row(
                &format!("SELECT COALESCE(group_concat(x, ', '), '') FROM ({sql})"),
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Every title as `id key:files`.
    fn titles(&self) -> String {
        self.text(
            "SELECT t.id || ' ' || t.name_key || ':' || COUNT(f.id) AS x
             FROM titles t LEFT JOIN files f ON f.title_id = t.id GROUP BY t.id ORDER BY t.id",
        )
    }
}

const SEASON_1: &[&str] = &[
    "TV/Show/Season 1/Show.S01E01.mkv",
    "TV/Show/Season 1/Show.S01E02.mkv",
];
const SEASON_2: &[&str] = &["TV/Show/Season 2/@Up.Show.S02E01.mkv"];

fn all(lists: &[&[&'static str]]) -> Vec<&'static str> {
    lists.concat()
}

#[test]
fn a_split_show_is_repaired_and_keeps_everything() {
    let mut library = Library::new(&[(1, "show", SEASON_1), (2, "up show", SEASON_2)]);
    library.run(
        "INSERT INTO progress (file_id, position, updated_at) SELECT id, id * 10, 1 FROM files;
         INSERT INTO title_tracks (title_id, sub_mode) VALUES (2, 'off');
         INSERT INTO season_markers (title_id, season, intro_end) VALUES (1, 1, 60), (2, 2, 90);",
    );
    let everything = all(&[SEASON_1, SEASON_2]);

    let summary = library.scan(&everything);
    assert_eq!((summary.regrouped, summary.updated), (1, 0));
    assert!(summary.changed());
    assert_eq!(library.titles(), "1 show:3");
    assert_eq!(
        library.text("SELECT position AS x FROM progress ORDER BY file_id"),
        "10.0, 20.0, 30.0"
    );
    assert_eq!(
        library.text("SELECT title_id || sub_mode AS x FROM title_tracks"),
        "1off"
    );
    assert_eq!(
        library.text("SELECT title_id || ':' || season AS x FROM season_markers ORDER BY season"),
        "1:1, 1:2"
    );
    // The new season still needs its episode names.
    assert_eq!(library.text("SELECT fetched_at AS x FROM titles"), "0");

    assert!(!library.scan(&everything).changed());
}

#[test]
fn the_users_own_match_is_the_one_that_stays() {
    let mut library = Library::new(&[(1, "show", SEASON_1), (2, "up show", SEASON_2)]);
    library.matched(1, 10, 2000);
    library.matched(2, 20, 2000);
    library.run("UPDATE titles SET match_locked = 1 WHERE id = 2");
    library.scan(&all(&[SEASON_1, SEASON_2]));
    assert_eq!(library.titles(), "2 show:3");
    assert_eq!(library.text("SELECT tmdb_id AS x FROM titles"), "20");
}

const ORIGINAL: &[&str] = &[
    "TV/Show/Classic/Season 1/Show.Classic.S01E01.mkv",
    "TV/Show/Classic/Season 2/Show.S02E01.mkv",
    "TV/Show/Classic/Season 2/Show.S02E02.mkv",
];
const REBOOT: &[&str] = &[
    "TV/Show/Reboot/Season 1/Show.Reboot.S01E01.mkv",
    "TV/Show/Reboot/Season 2/Show.2016.S02E01.mkv",
    "TV/Show/Reboot/Season 2/Show.2016.S02E02.mkv",
    "TV/Show/Reboot/Season 2/Show.2016.S02E03.mkv",
];

#[test]
fn a_mixed_up_reboot_is_taken_apart() {
    let mixed = all(&[&ORIGINAL[1..], &REBOOT[1..]]);
    let mut library = Library::new(&[
        (1, "show", &mixed),
        (2, "show classic", &ORIGINAL[..1]),
        (3, "show reboot", &REBOOT[..1]),
    ]);
    library.matched(1, 16, 2016);
    library.matched(2, 5, 2005);
    library.matched(3, 16, 2016);
    let everything = all(&[ORIGINAL, REBOOT]);

    library.scan(&everything);
    assert_eq!(library.titles(), "1 show 2016:4, 2 show classic:3");
    assert_eq!(
        library.text("SELECT tmdb_id AS x FROM titles ORDER BY id"),
        "16, 5"
    );
    assert!(!library.scan(&everything).changed());
}

#[test]
fn a_match_from_another_year_is_looked_up_again() {
    let mixed = all(&[&ORIGINAL[1..], &REBOOT[1..]]);
    let mut library = Library::new(&[(1, "show", &mixed), (2, "show classic", &ORIGINAL[..1])]);
    library.matched(1, 5, 2005);
    library.scan(&all(&[ORIGINAL, REBOOT]));
    assert_eq!(
        library.text("SELECT name_key || COALESCE(tmdb_id, '-') AS x FROM titles WHERE id = 1"),
        "show 2016-"
    );
}

const OTHER_NAME: &[&str] = &["Other/The.Show.S03E01.mkv"];

#[test]
fn shows_with_the_same_match_stay_joined() {
    let mut library = Library::new(&[(1, "show", SEASON_1), (2, "the show", OTHER_NAME)]);
    library.matched(1, 10, 2000);
    library.matched(2, 10, 2000);
    let everything = all(&[SEASON_1, OTHER_NAME]);

    assert_eq!(library.scan(&everything).regrouped, 1);
    assert_eq!(library.titles(), "1 show:3");
    assert!(!library.scan(&everything).changed());

    // New episodes with the other name follow.
    let more = all(&[SEASON_1, OTHER_NAME, &["Other/The.Show.S03E02.mkv"]]);
    assert_eq!(library.scan(&more).added, 1);
    assert_eq!(library.titles(), "1 show:4");
    // Even when the rest is gone for a while.
    library.scan(OTHER_NAME);
    assert_eq!(library.titles(), "1 show:4");
}

#[test]
fn the_same_match_with_the_same_episodes_stays_apart() {
    let mut library = Library::new(&[
        (1, "show", SEASON_1),
        (2, "the show", &["O/The.Show.S01E01.mkv"]),
    ]);
    library.matched(1, 10, 2000);
    library.matched(2, 10, 2000);
    let tx = library.0.transaction().unwrap();
    assert_eq!(join_same_titles(&tx).unwrap(), 0);
}

#[test]
fn an_unreadable_folder_changes_nothing() {
    let mut library = Library::new(&[]);
    let everything = all(&[ORIGINAL, REBOOT]);
    library.scan(&everything);
    let before = library.titles();

    let mut walk = Walk::default();
    walk.unreadable.push(PathBuf::from("TV/Show/Classic"));
    for path in REBOOT {
        walk.files.push(FoundFile {
            path: (*path).to_string(),
            parse_path: PathBuf::from(path),
            size: 5,
            mtime: 7,
        });
    }
    assert!(!apply(&mut library.0, walk, 100).unwrap().changed());
    assert_eq!(library.titles(), before);
}

#[test]
fn names_can_change_places() {
    // The title with the plain name has no files left on disk.
    let gone: &[&str] = &["TV/Old/Show.S09E01.mkv"];
    let mut library = Library::new(&[(1, "show", gone), (2, "up show", SEASON_1)]);
    library.scan(SEASON_1);
    assert_eq!(library.titles(), "2 show:3");
}

#[test]
fn episodes_stored_as_movies_become_a_show() {
    let mut library = Library::new(&[]);
    library.run(
        "INSERT INTO titles (id, kind, name_key, guessed_title, guessed_year, fetched_at) VALUES
           (1, 'movie', 'town e01', 'Town E01', NULL, 50),
           (2, 'movie', 'town e02', 'Town E02', NULL, 50),
           (3, 'movie', 'film unrated 2007', 'Film UNRATED', 2007, 50);
         INSERT INTO files (id, path, title_id, size, mtime, added_at) VALUES
           (1, 'TV/Town/Town E01.mkv', 1, 5, 7, 1),
           (2, 'TV/Town/Town E02.mkv', 2, 5, 7, 1),
           (3, 'Movies/Film.UNRATED.2007.mkv', 3, 5, 7, 1);
         INSERT INTO progress (file_id, position, updated_at) VALUES (2, 20, 1);",
    );
    let paths = [
        "TV/Town/Town E01.mkv",
        "TV/Town/Town E02.mkv",
        "Movies/Film.UNRATED.2007.mkv",
    ];
    library.scan(&paths);
    assert_eq!(library.titles(), "3 film 2007:1, 4 town:2");
    assert_eq!(library.text("SELECT file_id AS x FROM progress"), "2");
    // It is looked up again with the better name.
    let waiting = "SELECT COUNT(*) AS x FROM titles WHERE fetched_at IS NULL";
    assert_eq!(library.text(waiting), "2");
    assert!(!library.scan(&paths).changed());
}
