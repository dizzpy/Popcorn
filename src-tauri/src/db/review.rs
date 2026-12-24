//! What Popcorn is not sure about, and what the user says about it.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::join::join_same_titles;
use crate::error::{AppError, AppResult};
use crate::library::group::{normalize, TitleKind};
use crate::library::names::same_name;
use crate::library::parse;
use crate::library::scan::regroup;

#[derive(Debug, Serialize)]
pub struct Review {
    pub items: Vec<ReviewItem>,
    pub hidden: Vec<HiddenFile>,
    pub total_files: usize,
}

/// A title that may be wrong.
#[derive(Debug, Serialize)]
pub struct ReviewItem {
    pub title_id: i64,
    pub reason: Reason,
    /// The best guess, which is a show for an episode without a number.
    pub kind: &'static str,
    pub title: String,
    pub year: Option<i64>,
    pub poster_path: Option<String>,
    pub overview: Option<String>,
    pub tmdb_id: Option<i64>,
    /// The season of an episode without a number.
    pub season: Option<u32>,
    /// The title and year in the file name.
    pub file_title: String,
    pub file_year: Option<i64>,
    /// What to search for first.
    pub search: String,
    pub files: Vec<ReviewFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// In a season folder, but without an episode number.
    Unnumbered,
    /// The folder names another movie.
    Folder,
    Year,
    Name,
    Several,
    /// Hardly anyone on TMDB knows it.
    Obscure,
    Seasons,
    /// TMDB has nothing like it.
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct ReviewFile {
    pub file_id: i64,
    pub filename: String,
    /// Inside the media folder.
    pub folder: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct HiddenFile {
    pub path: String,
    pub filename: String,
    pub folder: String,
}

/// What the user says some files are.
#[derive(Debug)]
pub struct NewAnswer {
    pub kind: TitleKind,
    pub title: String,
    pub year: Option<u16>,
    pub tmdb_id: Option<i64>,
    pub season: Option<u32>,
    /// The number of the first file. The others follow in order.
    pub episode: Option<u32>,
}

struct TitleRow {
    id: i64,
    kind: String,
    guessed_title: String,
    guessed_year: Option<i64>,
    tmdb_id: Option<i64>,
    title: Option<String>,
    year: Option<i64>,
    poster_path: Option<String>,
    overview: Option<String>,
    doubt: Option<String>,
    /// It was searched for on TMDB.
    searched: bool,
    decided: bool,
}

struct FileRow {
    path: String,
    /// The user said what it is.
    answered: bool,
    file: ReviewFile,
}

fn parts(root: &Path, path: &str) -> (PathBuf, String, String) {
    let path = Path::new(path);
    let inside = path
        .strip_prefix(root.parent().unwrap_or(root))
        .unwrap_or(path);
    // The media folder itself is only named for the files right inside it.
    let folder = path
        .parent()
        .and_then(|folder| folder.strip_prefix(root).ok())
        .filter(|folder| !folder.as_os_str().is_empty())
        .or(inside.parent());
    let text = |part: Option<&std::ffi::OsStr>| {
        part.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    (
        inside.to_path_buf(),
        text(inside.file_name()),
        text(folder.map(Path::as_os_str)),
    )
}

pub fn review(conn: &Connection, root: &Path) -> AppResult<Review> {
    let titles = title_rows(conn)?;
    let mut files = file_rows(conn, root)?;
    let total_files = files.values().map(Vec::len).sum();
    let mut in_folder: BTreeMap<String, usize> = BTreeMap::new();
    for row in files.values().flatten() {
        *in_folder.entry(row.file.folder.clone()).or_default() += 1;
    }

    let mut items = Vec::new();
    for title in titles.iter().filter(|title| !title.decided) {
        let Some(rows) = files.remove(&title.id) else {
            continue;
        };
        let is_movie = title.kind == TitleKind::Movie.as_str();
        let mut item = ReviewItem {
            title_id: title.id,
            reason: Reason::Unknown,
            kind: if is_movie { "movie" } else { "show" },
            title: title
                .title
                .clone()
                .unwrap_or_else(|| title.guessed_title.clone()),
            year: title.year.or(title.guessed_year),
            poster_path: title.poster_path.clone(),
            overview: title.overview.clone(),
            tmdb_id: title.tmdb_id,
            season: None,
            file_title: title.guessed_title.clone(),
            file_year: title.guessed_year,
            search: title.guessed_title.clone(),
            files: Vec::new(),
        };
        let clues = rows
            .iter()
            .filter(|row| is_movie && !row.answered)
            .map(|row| (row, parts(root, &row.path).0));
        let mut found = None;
        for (row, path) in clues {
            if let Some((show, season)) = parse::unnumbered_episode(&path) {
                found = Some(Reason::Unnumbered);
                suggest_episode(&mut item, &titles, show, season);
                break;
            }
            let alone = in_folder.get(&row.file.folder) == Some(&1);
            if let Some(other) = parse::other_movie_in_folder(&path).filter(|_| alone) {
                // TMDB may have settled it, when it knows both names.
                if !same_name(&other, &item.title) {
                    found = Some(Reason::Folder);
                    item.search = other;
                    break;
                }
            }
        }
        let Some(reason) = found.or_else(|| doubt_of(title)) else {
            continue;
        };
        item.reason = reason;
        item.files = rows.into_iter().map(|row| row.file).collect();
        item.files.sort_by(|a, b| {
            in_order(&a.folder, &b.folder).then_with(|| in_order(&a.filename, &b.filename))
        });
        items.push(item);
    }
    items.sort_by(|a, b| {
        let first = |item: &ReviewItem| {
            let file = item.files.first();
            file.map(|f| (f.folder.clone(), f.filename.clone()))
                .unwrap_or_default()
        };
        let (a, b) = (first(a), first(b));
        in_order(&a.0, &b.0).then_with(|| in_order(&a.1, &b.1))
    });
    Ok(Review {
        items,
        hidden: hidden_files(conn, root)?,
        total_files,
    })
}

fn doubt_of(title: &TitleRow) -> Option<Reason> {
    match title.doubt.as_deref() {
        Some("year") => Some(Reason::Year),
        Some("name") => Some(Reason::Name),
        Some("several") => Some(Reason::Several),
        Some("obscure") => Some(Reason::Obscure),
        Some("seasons") => Some(Reason::Seasons),
        _ => (title.tmdb_id.is_none() && title.searched).then_some(Reason::Unknown),
    }
}

/// The best guess for an episode without a number is the show of its folder.
fn suggest_episode(item: &mut ReviewItem, titles: &[TitleRow], show: String, season: u32) {
    let name = normalize(&show);
    let known = titles.iter().find(|title| {
        let named = |title: &str| normalize(title) == name;
        title.kind == TitleKind::Show.as_str()
            && (named(&title.guessed_title) || title.title.as_deref().is_some_and(named))
    });
    item.kind = "show";
    item.season = Some(season);
    item.search.clone_from(&show);
    item.title = known.and_then(|t| t.title.clone()).unwrap_or(show);
    item.year = known.and_then(|t| t.year.or(t.guessed_year));
    item.poster_path = known.and_then(|t| t.poster_path.clone());
    item.overview = known.and_then(|t| t.overview.clone());
    item.tmdb_id = known.and_then(|t| t.tmdb_id);
}

fn title_rows(conn: &Connection) -> AppResult<Vec<TitleRow>> {
    let mut statement = conn.prepare(
        "SELECT id, kind, guessed_title, guessed_year, tmdb_id,
                json_extract(metadata_json, '$.title'), json_extract(metadata_json, '$.year'),
                poster_path, doubt, COALESCE(fetched_at, 0) > 0, match_locked OR reviewed,
                json_extract(metadata_json, '$.overview')
         FROM titles ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(TitleRow {
            id: row.get(0)?,
            kind: row.get(1)?,
            guessed_title: row.get(2)?,
            guessed_year: row.get(3)?,
            tmdb_id: row.get(4)?,
            title: row.get(5)?,
            year: row.get(6)?,
            poster_path: row.get(7)?,
            doubt: row.get(8)?,
            searched: row.get(9)?,
            decided: row.get(10)?,
            overview: row.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The files on disk, by title.
fn file_rows(conn: &Connection, root: &Path) -> AppResult<BTreeMap<i64, Vec<FileRow>>> {
    let mut statement = conn.prepare(
        "SELECT title_id, id, path, season, episode,
                path IN (SELECT path FROM file_answers)
         FROM files WHERE missing = 0",
    )?;
    let rows = statement.query_map([], |row| {
        let path: String = row.get(2)?;
        let (_, filename, folder) = parts(root, &path);
        let file = ReviewFile {
            file_id: row.get(1)?,
            filename,
            folder,
            season: row.get(3)?,
            episode: row.get(4)?,
        };
        let answered = row.get(5)?;
        Ok((
            row.get(0)?,
            FileRow {
                path,
                answered,
                file,
            },
        ))
    })?;
    let mut files: BTreeMap<i64, Vec<FileRow>> = BTreeMap::new();
    for row in rows {
        let (title_id, file) = row?;
        files.entry(title_id).or_default().push(file);
    }
    Ok(files)
}

fn hidden_files(conn: &Connection, root: &Path) -> AppResult<Vec<HiddenFile>> {
    let mut statement =
        conn.prepare("SELECT path FROM file_answers WHERE kind = 'hidden' ORDER BY path")?;
    let rows = statement.query_map([], |row| {
        let path: String = row.get(0)?;
        let (_, filename, folder) = parts(root, &path);
        Ok(HiddenFile {
            path,
            filename,
            folder,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Like a file manager sorts: `2` comes before `10`.
fn in_order(a: &str, b: &str) -> Ordering {
    let pieces = |name: &str| {
        let mut result: Vec<(u64, String)> = Vec::new();
        let mut rest = name.to_lowercase();
        while !rest.is_empty() {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let text = rest[digits..]
                .find(|c: char| c.is_ascii_digit())
                .map_or(rest.len(), |end| digits + end);
            // A name without a number in front sorts after those that have one.
            let number = rest[..digits].parse().unwrap_or(u64::MAX);
            result.push((number, rest[digits..text].to_string()));
            rest = rest.split_off(text);
        }
        result
    };
    pieces(a).cmp(&pieces(b)).then_with(|| a.cmp(b))
}

/// The user says these titles are right.
pub fn accept(conn: &mut Connection, title_ids: &[i64]) -> AppResult<()> {
    let tx = conn.transaction()?;
    for id in title_ids {
        tx.execute(
            "UPDATE titles SET reviewed = 1, doubt = NULL WHERE id = ?1",
            [id],
        )?;
    }
    // It may be a title that is already there under another name.
    join_same_titles(&tx)?;
    tx.commit()?;
    Ok(())
}

fn paths_of(conn: &Connection, file_ids: &[i64]) -> AppResult<Vec<(String, FileNumbers)>> {
    let mut paths = Vec::new();
    for id in file_ids {
        let row = conn
            .query_row(
                "SELECT path, season, episode FROM files WHERE id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?))),
            )
            .optional()?
            .ok_or(AppError::NotFound)?;
        paths.push(row);
    }
    paths.sort_by(|a, b| in_order(&a.0, &b.0));
    Ok(paths)
}

type FileNumbers = (Option<u32>, Option<u32>);

/// Saves what the files are and groups the library again. Watch progress stays,
/// because it belongs to the files.
pub fn answer(
    conn: &mut Connection,
    root: &Path,
    file_ids: &[i64],
    answer: &NewAnswer,
    now: i64,
) -> AppResult<()> {
    if normalize(&answer.title).is_empty() {
        return Err(AppError::refused("Type a title first."));
    }
    let paths = paths_of(conn, file_ids)?;
    for (index, (path, (season, episode))) in paths.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let (season, episode) = match answer.kind {
            TitleKind::Movie => (None, None),
            TitleKind::Show => (
                answer.season.or(*season).or(Some(1)),
                match answer.episode {
                    Some(first) => Some(first.saturating_add(index)),
                    None => episode.or(Some(index + 1)),
                },
            ),
        };
        conn.execute(
            "INSERT OR REPLACE INTO file_answers (path, kind, title, year, season, episode, tmdb_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                path,
                answer.kind.as_str(),
                answer.title.trim(),
                answer.year,
                season,
                episode,
                answer.tmdb_id
            ],
        )?;
    }
    regroup(conn, root, &[], now).map(drop)
}

/// Takes files that are neither movies nor episodes out of the library.
pub fn hide(conn: &mut Connection, root: &Path, file_ids: &[i64], now: i64) -> AppResult<()> {
    for (path, _) in paths_of(conn, file_ids)? {
        conn.execute(
            "INSERT OR REPLACE INTO file_answers (path, kind) VALUES (?1, 'hidden')",
            [path],
        )?;
    }
    regroup(conn, root, &[], now).map(drop)
}

pub fn unhide(conn: &mut Connection, root: &Path, paths: &[String], now: i64) -> AppResult<()> {
    for path in paths {
        conn.execute(
            "DELETE FROM file_answers WHERE path = ?1 AND kind = 'hidden'",
            [path],
        )?;
    }
    regroup(conn, root, paths, now).map(drop)
}

#[cfg(test)]
mod tests;
