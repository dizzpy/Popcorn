use super::*;
use crate::db;
use crate::library::scan::{apply, walk};
use crate::tmdb::refresh::testing::TempDir;

/// A real folder, so that the scan after an answer can be checked too.
struct Library {
    dir: TempDir,
    conn: Connection,
}

impl Library {
    fn new(name: &str, files: &[&str]) -> Self {
        let mut library = Self {
            dir: TempDir::new(&format!("review-{name}")),
            conn: db::open_in_memory().unwrap(),
        };
        for file in files {
            library.touch(file);
        }
        library.scan();
        library
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("TV")
    }

    fn touch(&self, file: &str) {
        let path = self.root().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"video").unwrap();
    }

    fn scan(&mut self) {
        let found = walk(&self.root(), |_| {}).unwrap();
        apply(&mut self.conn, found, 100).unwrap();
    }

    fn run(&self, sql: &str) {
        self.conn.execute_batch(sql).unwrap();
    }

    fn id(&self, file: &str) -> i64 {
        // The database has the separators of the system.
        let file = file.replace('/', std::path::MAIN_SEPARATOR_STR);
        self.conn
            .query_row(
                "SELECT id FROM files WHERE path LIKE '%' || ?1",
                [file],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Each title with its episodes, for example `show Dark: 1x1 1x2`.
    fn titles(&self) -> Vec<String> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT t.kind || ' ' || t.guessed_title || ':' ||
                   group_concat(COALESCE(' ' || f.season || 'x' || f.episode, ' file'), '')
                 FROM titles t JOIN (SELECT * FROM files ORDER BY season, episode) f
                   ON f.title_id = t.id AND f.missing = 0
                 GROUP BY t.id ORDER BY t.kind, t.guessed_title, t.id",
            )
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn review(&self) -> Review {
        review(&self.conn, &self.root()).unwrap()
    }

    fn reasons(&self) -> Vec<(String, Reason)> {
        let items = self.review().items.into_iter();
        items.map(|i| (i.file_title, i.reason)).collect()
    }

    fn answer(&mut self, files: &[&str], new: NewAnswer) {
        let ids: Vec<_> = files.iter().map(|f| self.id(f)).collect();
        let root = self.root();
        answer(&mut self.conn, &root, &ids, &new, 200).unwrap();
        // What was said must still hold after the next scan.
        let now = self.titles();
        self.scan();
        assert_eq!(self.titles(), now, "a scan changed the answer");
    }

    fn watched(&self) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM progress p JOIN files f ON f.id = p.file_id AND f.missing = 0",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

fn movie(title: &str, year: Option<u16>, tmdb_id: Option<i64>) -> NewAnswer {
    NewAnswer {
        kind: TitleKind::Movie,
        title: title.into(),
        year,
        tmdb_id,
        season: None,
        episode: None,
    }
}

fn show(title: &str, tmdb_id: Option<i64>, season: u32, episode: u32) -> NewAnswer {
    NewAnswer {
        kind: TitleKind::Show,
        season: Some(season),
        episode: Some(episode),
        ..movie(title, None, tmdb_id)
    }
}

#[test]
fn only_doubtful_titles_are_listed() {
    let library = Library::new(
        "list",
        &[
            "Fine.2001.mkv",
            "Unsure.2002.mkv",
            "Nothing.2003.mkv",
            "Waiting.2004.mkv",
            "Mine.2005.mkv",
            "Dark/Season 2/Dark S02E01.mkv",
            "Dark/Season 2/The Door.mkv",
            "Prey (2022)/Skull.2022.mkv",
        ],
    );
    library.run(
        "UPDATE titles SET tmdb_id = id, fetched_at = 9, metadata_json = json_object('title', guessed_title)
           WHERE guessed_title NOT IN ('Nothing', 'Waiting');
         UPDATE titles SET fetched_at = 9 WHERE guessed_title = 'Nothing';
         UPDATE titles SET doubt = 'year' WHERE guessed_title IN ('Unsure', 'Mine');
         UPDATE titles SET match_locked = 1 WHERE guessed_title = 'Mine';",
    );
    let found: Vec<_> = library.reasons();
    let expected = [
        ("The Door", Reason::Unnumbered),
        ("Skull", Reason::Folder),
        ("Nothing", Reason::Unknown),
        ("Unsure", Reason::Year),
    ];
    let mut found: Vec<_> = found.iter().map(|(t, r)| (t.as_str(), *r)).collect();
    let mut expected = expected.to_vec();
    found.sort_by_key(|(title, _)| *title);
    expected.sort_by_key(|(title, _)| *title);
    assert_eq!(found, expected);

    let review = library.review();
    assert_eq!(review.total_files, 8);
    let door = review.items.iter().find(|i| i.season.is_some()).unwrap();
    assert_eq!((door.kind, door.title.as_str()), ("show", "Dark"));
    assert_eq!(door.season, Some(2));
    assert!(door.tmdb_id.is_some());
}

#[test]
fn an_accepted_title_is_not_asked_about_again() {
    let mut library = Library::new("accept", &["Old.2001.mkv", "Dark/Season 1/The Door.mkv"]);
    library.run("UPDATE titles SET fetched_at = 9, doubt = 'name'");
    let ids: Vec<_> = library.review().items.iter().map(|i| i.title_id).collect();
    assert_eq!(ids.len(), 2);
    accept(&mut library.conn, &ids).unwrap();
    library.scan();
    assert_eq!(library.reasons(), []);
}

#[test]
fn a_file_joins_the_show_it_belongs_to() {
    let mut library = Library::new(
        "join",
        &[
            "Dark/Season 1/Dark S01E01.mkv",
            "Dark/Season 1/The Door.mkv",
            "Dark/Season 1/The Key.mkv",
        ],
    );
    library.run(
        "UPDATE titles SET tmdb_id = 7 WHERE kind = 'show';
         INSERT INTO progress (file_id, position, updated_at) SELECT id, 90, 1 FROM files;",
    );
    library.answer(
        &["The Door.mkv", "The Key.mkv"],
        show("Dark", Some(7), 1, 2),
    );
    assert_eq!(library.titles(), ["show Dark: 1x1 1x2 1x3"]);
    assert_eq!(library.watched(), 3);
    assert_eq!(library.reasons(), []);
}

#[test]
fn a_name_typed_by_hand_is_enough() {
    let mut library = Library::new(
        "hand",
        &["Dark/Dark S01E01.mkv", "x/abc.mkv", "x/def.mkv", "x/10.mkv"],
    );
    library.answer(&["x/abc.mkv"], show("dark", None, 1, 2));
    library.answer(&["x/def.mkv"], movie("Our Wedding", Some(2019), None));
    assert_eq!(
        library.titles()[..2],
        ["movie 10: file", "movie Our Wedding: file"].map(String::from)[..]
    );
    assert!(library.titles().contains(&"show Dark: 1x1 1x2".to_string()));
    // Nothing on TMDB is no reason to ask again.
    library.run("UPDATE titles SET fetched_at = 9");
    assert!(!library.reasons().iter().any(|(t, _)| t == "Our Wedding"));
}

#[test]
fn one_movie_under_two_names_becomes_one() {
    let mut library = Library::new("movies", &["Heat.1995.mkv", "Haet.1995.mkv"]);
    library.run("INSERT INTO progress (file_id, position, updated_at) SELECT id, 90, 1 FROM files");
    library.run(
        "UPDATE titles SET tmdb_id = 5, metadata_json = json_object('title', 'Heat');
         UPDATE titles SET doubt = 'name' WHERE guessed_title = 'Haet';",
    );
    library.scan();
    assert_eq!(library.titles().len(), 2, "a doubtful match joins nothing");
    let id = library.review().items[0].title_id;
    accept(&mut library.conn, &[id]).unwrap();
    for _ in 0..2 {
        library.scan();
        let titles = library.titles();
        assert_eq!(titles.len(), 1, "{titles:?}");
        assert!(titles[0].ends_with(": file file"));
    }
    assert_eq!(library.watched(), 2);
}

#[test]
fn a_whole_folder_becomes_one_show() {
    let mut library = Library::new(
        "folder",
        &["new/part 1.mkv", "new/part 2.mkv", "new/part 10.mkv"],
    );
    let files = ["new/part 10.mkv", "new/part 2.mkv", "new/part 1.mkv"];
    library.answer(&files, show("My Show", Some(5), 3, 4));
    assert_eq!(library.titles(), ["show My Show: 3x4 3x5 3x6"]);
    let last: i64 = library
        .conn
        .query_row(
            "SELECT episode FROM files WHERE path LIKE '%part 10.mkv'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(last, 6);
    let (tmdb_id, locked): (i64, bool) = library
        .conn
        .query_row("SELECT tmdb_id, match_locked FROM titles", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!((tmdb_id, locked), (5, true));
}

#[test]
fn an_answer_beats_the_folder_and_the_name() {
    let mut library = Library::new(
        "beats",
        &[
            "Show/Season 1/Show S01E01.mkv",
            "Show/Season 1/Show S01E02.mkv",
            "Show/Season 2/Show S02E01.mkv",
        ],
    );
    library.run("UPDATE titles SET tmdb_id = 7, metadata_json = json_object('title', 'Show')");
    library.answer(&["S02E01.mkv"], show("Show", Some(8), 1, 1));
    assert_eq!(library.titles(), ["show Show: 1x1 1x2", "show Show: 1x1"]);
    // Changing one's mind puts it back.
    library.answer(&["S02E01.mkv"], show("Show", Some(7), 2, 1));
    assert_eq!(library.titles(), ["show Show: 1x1 1x2 2x1"]);
    // Named a movie after all.
    library.answer(&["S02E01.mkv"], movie("Show", Some(2020), Some(9)));
    assert_eq!(library.titles(), ["movie Show: file", "show Show: 1x1 1x2"]);
}

#[test]
fn hidden_files_come_back_with_their_progress() {
    let mut library = Library::new("hide", &["Dark.S01E01.mkv", "party.mkv"]);
    library.run("INSERT INTO progress (file_id, position, updated_at) SELECT id, 90, 1 FROM files");
    let (root, party) = (library.root(), library.id("party.mkv"));
    hide(&mut library.conn, &root, &[party], 200).unwrap();
    library.scan();
    assert_eq!(library.titles(), ["show Dark: 1x1"]);
    let hidden = library.review().hidden;
    assert_eq!(hidden.len(), 1);
    assert_eq!(
        (&*hidden[0].filename, &*hidden[0].folder),
        ("party.mkv", "TV")
    );

    unhide(&mut library.conn, &root, &[hidden[0].path.clone()], 300).unwrap();
    assert_eq!(library.titles().len(), 2);
    assert_eq!(library.watched(), 2);
    assert!(library.review().hidden.is_empty());
}

/// Many answers in a row: each file must stay what was said about it last, and
/// nothing else may move.
#[test]
fn any_mix_of_answers_holds() {
    type Said = (String, Option<i64>, Option<u32>, Option<u32>);
    let mut seed: u64 = 7;
    let mut random = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % below
    };
    let files: Vec<String> = ["Dark", "Dark Omega", "Lost"]
        .iter()
        .flat_map(|show| {
            (1..=3).flat_map(move |season| {
                (1..=3).map(move |e| format!("{show}/Season {season}/{show} S0{season}E0{e}.mkv"))
            })
        })
        .chain((1..=4).map(|n| format!("Films/Film {n} (200{n}).mkv")))
        .collect();
    let names: Vec<_> = files.iter().map(String::as_str).collect();
    for round in 0..12 {
        let mut library = Library::new(&format!("mix{round}"), &names);
        library.run(
            "UPDATE titles SET tmdb_id = 100 + id, metadata_json = json_object('title', guessed_title);
             INSERT INTO progress (file_id, position, updated_at) SELECT id, id, 1 FROM files;",
        );
        let root = library.root();
        let now = |library: &Library| -> BTreeMap<i64, Said> {
            let mut statement = library
                .conn
                .prepare(
                    "SELECT f.id, CASE WHEN f.missing THEN 'hidden' ELSE t.kind END,
                            t.tmdb_id, f.season, f.episode
                     FROM files f JOIN titles t ON t.id = f.title_id",
                )
                .unwrap();
            let rows = statement
                .query_map([], |r| {
                    Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                })
                .unwrap();
            rows.collect::<Result<_, _>>().unwrap()
        };
        let mut expected = now(&library);
        for step in 0..15 {
            let id = *expected
                .keys()
                .nth(usize::try_from(random(files.len() as u64)).unwrap())
                .unwrap();
            let tmdb_id = 101 + i64::try_from(random(10)).unwrap();
            let (season, episode) = (1 + random(3), 1 + random(5));
            let numbers = (
                u32::try_from(season).unwrap(),
                u32::try_from(episode).unwrap(),
            );
            let title =
                ["Dark", "Dark Omega", "Lost", "Film 1"][usize::try_from(random(4)).unwrap()];
            let said: Said = match random(3) {
                0 => {
                    hide(&mut library.conn, &root, &[id], 200).unwrap();
                    ("hidden".into(), None, None, None)
                }
                1 => {
                    let new = movie(title, None, Some(tmdb_id));
                    answer(&mut library.conn, &root, &[id], &new, 200).unwrap();
                    ("movie".into(), Some(tmdb_id), None, None)
                }
                _ => {
                    let new = show(title, Some(tmdb_id), numbers.0, numbers.1);
                    answer(&mut library.conn, &root, &[id], &new, 200).unwrap();
                    (
                        "show".into(),
                        Some(tmdb_id),
                        Some(numbers.0),
                        Some(numbers.1),
                    )
                }
            };
            expected.insert(id, said);
            library.scan();
            for (id, found) in now(&library) {
                let said = &expected[&id];
                let same = if said.0 == "hidden" {
                    found.0 == "hidden"
                } else {
                    found == *said
                };
                assert!(
                    same,
                    "round {round}, step {step}, file {id}: {said:?} became {found:?}"
                );
            }
        }
        assert_eq!(
            library.watched(),
            i64::try_from(expected.values().filter(|said| said.0 != "hidden").count()).unwrap()
        );
    }
}

#[test]
fn a_title_is_needed() {
    let mut library = Library::new("empty", &["party.mkv"]);
    let (root, id) = (library.root(), library.id("party.mkv"));
    let result = answer(
        &mut library.conn,
        &root,
        &[id],
        &movie(" - ", None, None),
        1,
    );
    assert!(result.is_err());
}

#[test]
fn numbers_sort_like_in_a_file_manager() {
    let mut names = ["b", "Part 10", "part 2", "a 1x3", "2", "10"];
    names.sort_by(|a, b| in_order(a, b));
    assert_eq!(names, ["2", "10", "a 1x3", "b", "part 2", "Part 10"]);
}
