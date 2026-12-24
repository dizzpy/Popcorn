//! Walks the media folder and brings the database in line with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusqlite::{Connection, Transaction};
use walkdir::{DirEntry, WalkDir};

use super::answers::{self, AnswerKind, Answered};
use super::assign::{assign, Entry, KnownFile, Said};
use super::group::group;
use super::parse;
use crate::db::join::join_same_titles;
use crate::error::{AppError, AppResult};

#[derive(Debug)]
pub struct FoundFile {
    pub path: String,
    /// The path starting at the media folder's own name, as the parser wants it.
    pub parse_path: PathBuf,
    pub size: i64,
    pub mtime: i64,
}

#[derive(Debug, Default)]
pub struct Walk {
    pub files: Vec<FoundFile>,
    /// Places we could not read. Files below them are not marked missing.
    pub unreadable: Vec<PathBuf>,
    /// The folder that holds the media folder.
    parent: PathBuf,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ScanSummary {
    pub added: usize,
    pub updated: usize,
    pub missing: usize,
    /// Unchanged files or shows that now belong to another title.
    pub regrouped: usize,
}

impl ScanSummary {
    pub fn changed(&self) -> bool {
        self.added + self.updated + self.missing + self.regrouped > 0
    }
}

fn parse_path(parent: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(parent).unwrap_or(path).to_path_buf()
}

/// Fails if the folder itself cannot be read (say, an unplugged drive), so that
/// the whole library is not marked missing by mistake.
pub fn walk(root: &Path, mut on_found: impl FnMut(usize)) -> AppResult<Walk> {
    std::fs::read_dir(root).map_err(|_| AppError::FolderUnavailable)?;
    let parent = root.parent().unwrap_or(root);
    let mut result = Walk {
        parent: parent.to_path_buf(),
        ..Walk::default()
    };

    let visible = |entry: &DirEntry| {
        entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.')
    };
    for entry in WalkDir::new(root)
        .follow_links(true)
        .into_iter()
        .filter_entry(visible)
    {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                log::warn!("skipping unreadable entry: {error}");
                result
                    .unreadable
                    .extend(error.path().map(Path::to_path_buf));
                continue;
            }
        };
        if !entry.file_type().is_file() || !parse::is_video(entry.path()) {
            continue;
        }
        let (Some(path), Ok(meta)) = (entry.path().to_str(), entry.metadata()) else {
            continue;
        };
        if parse::is_ignored(&entry.file_name().to_string_lossy(), meta.len()) {
            continue;
        }
        result.files.push(FoundFile {
            path: path.to_string(),
            parse_path: parse_path(parent, entry.path()),
            size: i64::try_from(meta.len()).unwrap_or(i64::MAX),
            mtime: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0)),
        });
        on_found(result.files.len());
    }
    // A stable order, so the same file always names a new title.
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

/// Compares what is on disk with the database by path, size and mtime.
///
/// Every file is grouped again each time, not only the changed ones: which show
/// an episode belongs to can depend on the files around it. This is also how a
/// library from an older version is corrected. What the user said about a file
/// is kept apart from that, so no clue can change it.
pub fn apply(conn: &mut Connection, walk: Walk, now: i64) -> AppResult<ScanSummary> {
    let tx = conn.transaction()?;
    let mut known = known_files(&tx)?;
    let mut summary = ScanSummary::default();
    let answers = answers::load(&tx)?;
    let mut entries = Vec::new();

    for file in walk.files {
        let old = known.remove(&file.path);
        let is_hidden = answers
            .get(&file.path)
            .is_some_and(|answer| answer.kind == AnswerKind::Hidden);
        if is_hidden {
            // It stays in the database, so it can come back with its progress.
            if let Some(old) = old.filter(|old| !old.missing) {
                tx.execute("UPDATE files SET missing = 1 WHERE id = ?1", [old.id])?;
                summary.missing += 1;
            }
            continue;
        }
        let changed = !old
            .as_ref()
            .is_some_and(|old| !old.missing && old.size == file.size && old.mtime == file.mtime);
        if changed && old.is_some() {
            summary.updated += 1;
        } else if changed {
            summary.added += 1;
        }
        entries.push(Entry {
            file,
            known: old,
            changed,
            said: None,
        });
    }

    for (path, old) in known {
        if old.missing {
            continue;
        }
        let hidden_by_error = walk
            .unreadable
            .iter()
            .any(|dir| Path::new(&path).starts_with(dir));
        if hidden_by_error {
            // Still a clue for the files around it.
            entries.push(Entry {
                file: FoundFile {
                    parse_path: parse_path(&walk.parent, Path::new(&path)),
                    size: old.size,
                    mtime: old.mtime,
                    path,
                },
                known: Some(old),
                changed: false,
                said: None,
            });
        } else {
            tx.execute("UPDATE files SET missing = 1 WHERE id = ?1", [old.id])?;
            summary.missing += 1;
        }
    }

    entries.sort_by(|a, b| a.file.path.cmp(&b.file.path));
    let mut answered = Vec::new();
    let mut chosen = Vec::new();
    let mut unanswered = Vec::new();
    for mut entry in entries {
        match answers.get(&entry.file.path) {
            Some(answer) => {
                if let AnswerKind::Is(kind) = answer.kind {
                    entry.said = Some(Said {
                        tmdb_id: answer.tmdb_id,
                    });
                    chosen.push((entry.file.path.clone(), answer.tmdb_id));
                    answered.push(Answered {
                        kind,
                        answer: answer.clone(),
                        entry,
                    });
                }
            }
            None => unanswered.push(entry),
        }
    }
    let mut groups = group(unanswered.into_iter().filter_map(|entry| {
        let media = parse::parse(&entry.file.parse_path)?;
        Some((media, entry.file.parse_path.clone(), entry))
    }));
    answers::place(&tx, &mut groups, answered)?;
    summary.regrouped = assign(&tx, &groups, now)?;
    answers::settle(&tx, &chosen)?;
    tx.execute(
        "DELETE FROM titles WHERE id NOT IN (SELECT title_id FROM files)",
        [],
    )?;
    summary.regrouped += join_same_titles(&tx)?;
    tx.commit()?;
    Ok(summary)
}

/// Groups the files again from what the database says is on disk, to apply an
/// answer at once. `back` are files that were hidden until now.
pub fn regroup(
    conn: &mut Connection,
    root: &Path,
    back: &[String],
    now: i64,
) -> AppResult<ScanSummary> {
    let parent = root.parent().unwrap_or(root);
    let files = {
        let mut statement =
            conn.prepare("SELECT path, size, mtime, missing FROM files ORDER BY path")?;
        let rows = statement.query_map([], |row| {
            let path: String = row.get(0)?;
            let file = FoundFile {
                parse_path: parse_path(parent, Path::new(&path)),
                path,
                size: row.get(1)?,
                mtime: row.get(2)?,
            };
            Ok((file, row.get::<_, bool>(3)?))
        })?;
        rows.filter(|row| {
            row.as_ref().map_or(true, |(file, missing)| {
                !missing || back.contains(&file.path)
            })
        })
        .map(|row| row.map(|(file, _)| file))
        .collect::<Result<Vec<_>, _>>()?
    };
    let walk = Walk {
        files,
        unreadable: Vec::new(),
        parent: parent.to_path_buf(),
    };
    apply(conn, walk, now)
}

fn known_files(tx: &Transaction<'_>) -> AppResult<HashMap<String, KnownFile>> {
    let mut statement =
        tx.prepare("SELECT path, id, title_id, season, episode, size, mtime, missing FROM files")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            KnownFile {
                id: row.get(1)?,
                title_id: row.get(2)?,
                season: row.get(3)?,
                episode: row.get(4)?,
                size: row.get(5)?,
                mtime: row.get(6)?,
                missing: row.get(7)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::db::{self, queries::list_titles};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("popcorn-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn touch(&self, relative: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"video").unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scan(conn: &mut Connection, root: &Path) -> ScanSummary {
        let walk = walk(root, |_| {}).unwrap();
        apply(conn, walk, 100).unwrap()
    }

    #[test]
    fn adds_hides_and_restores_files() {
        let dir = TempDir::new("scan");
        dir.touch("The.Matrix.1999.mkv");
        dir.touch("Dark/Season 1/Episode 01.mkv");
        dir.touch("Dark/Season 1/Episode 02.mkv");
        dir.touch(".trash/Hidden.mkv");
        dir.touch("movie-sample.mkv");
        let mut conn = db::open_in_memory().unwrap();

        assert_eq!(scan(&mut conn, &dir.0).added, 3);
        let titles = list_titles(&conn).unwrap();
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[0].title, "Dark");
        assert_eq!(titles[0].file_count, 2);
        assert!(!scan(&mut conn, &dir.0).changed());

        let movie = dir.0.join("The.Matrix.1999.mkv");
        conn.execute(
            "INSERT INTO progress (file_id, position, updated_at)
             SELECT id, 90, 1 FROM files WHERE path = ?1",
            [movie.to_str().unwrap()],
        )
        .unwrap();
        fs::remove_file(&movie).unwrap();
        assert_eq!(scan(&mut conn, &dir.0).missing, 1);
        assert_eq!(list_titles(&conn).unwrap().len(), 1);

        dir.touch("The.Matrix.1999.mkv");
        assert_eq!(scan(&mut conn, &dir.0).updated, 1);
        let kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM progress", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 1);
    }

    #[test]
    fn an_unavailable_folder_is_an_error() {
        let result = walk(Path::new("/definitely/not/here"), |_| {});
        assert!(matches!(result, Err(AppError::FolderUnavailable)));
    }
}
