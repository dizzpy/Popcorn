//! What the user said a file is. It wins over its name, its folder and TMDB.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Transaction};

use super::assign::Entry;
use super::group::{normalize, Identity, TitleGroup, TitleKind};
use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerKind {
    Is(TitleKind),
    /// Not a movie or an episode.
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub kind: AnswerKind,
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub tmdb_id: Option<i64>,
}

type Group = TitleGroup<Entry>;

/// A file that the user said something about.
#[derive(Debug)]
pub struct Answered {
    pub kind: TitleKind,
    pub answer: Answer,
    pub entry: Entry,
}

/// By path.
pub fn load(tx: &Transaction<'_>) -> AppResult<HashMap<String, Answer>> {
    let mut statement =
        tx.prepare("SELECT path, kind, title, year, season, episode, tmdb_id FROM file_answers")?;
    let rows = statement.query_map([], |row| {
        let kind = match row.get::<_, String>(1)?.as_str() {
            "movie" => AnswerKind::Is(TitleKind::Movie),
            "show" => AnswerKind::Is(TitleKind::Show),
            _ => AnswerKind::Hidden,
        };
        Ok((
            row.get(0)?,
            Answer {
                kind,
                title: row.get(2)?,
                year: row.get(3)?,
                season: row.get(4)?,
                episode: row.get(5)?,
                tmdb_id: row.get(6)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What is known about the titles in the database.
struct Known {
    kind: String,
    tmdb_id: Option<i64>,
    /// The name on TMDB.
    name: Option<String>,
}

fn known_titles(tx: &Transaction<'_>) -> AppResult<HashMap<i64, Known>> {
    let mut statement =
        tx.prepare("SELECT id, kind, tmdb_id, json_extract(metadata_json, '$.title') FROM titles")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            Known {
                kind: row.get(1)?,
                tmdb_id: row.get(2)?,
                name: row
                    .get::<_, Option<String>>(3)?
                    .map(|name| normalize(&name)),
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Adds the files to the group they were said to be in, or to a new one.
pub fn place(
    tx: &Transaction<'_>,
    groups: &mut Vec<Group>,
    answered: Vec<Answered>,
) -> AppResult<()> {
    if answered.is_empty() {
        return Ok(());
    }
    let titles = known_titles(tx)?;
    let mut taken: HashSet<(TitleKind, String)> = groups
        .iter()
        .map(|group| (group.kind, group.name_key.clone()))
        .collect();
    // The names of joined titles lead to the one they were joined into.
    let mut statement = tx.prepare("SELECT kind = 'show', name_key FROM joined_titles")?;
    for row in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (is_show, name_key) = row?;
        let kind = if is_show {
            TitleKind::Show
        } else {
            TitleKind::Movie
        };
        taken.insert((kind, name_key));
    }

    // Decided before anything is added, so that the order does not matter.
    let found = groups.len();
    let mut made: HashMap<(TitleKind, Option<i64>, String), usize> = HashMap::new();
    let mut touched = HashSet::new();
    for Answered {
        kind,
        answer,
        entry,
    } in answered
    {
        let name = normalize(&answer.title);
        let key = match (answer.tmdb_id, kind, answer.year) {
            (Some(id), ..) => (kind, Some(id), String::new()),
            (None, TitleKind::Movie, Some(year)) => (kind, None, format!("{name} {year}")),
            _ => (kind, None, name.clone()),
        };
        let index = match made.get(&key) {
            Some(index) => *index,
            None => {
                let home = find_home(&groups[..found], &titles, kind, &answer, &name);
                let index = home.unwrap_or_else(|| {
                    groups.push(TitleGroup {
                        kind,
                        name_key: free_name(&mut taken, kind, &name, answer.year),
                        title: answer.title.clone(),
                        year: answer.year,
                        files: Vec::new(),
                    });
                    groups.len() - 1
                });
                made.insert(key, index);
                index
            }
        };
        let group = &mut groups[index];
        let identity = Identity {
            kind,
            name_key: group.name_key.clone(),
            title: group.title.clone(),
            year: group.year,
            season: answer.season,
            episode: answer.episode,
        };
        group.files.push((identity, entry));
        touched.insert(index);
    }
    for index in touched {
        groups[index]
            .files
            .sort_by_key(|(id, _)| (id.season, id.episode));
    }
    Ok(())
}

/// The group that already is what the user named.
fn find_home(
    groups: &[Group],
    titles: &HashMap<i64, Known>,
    kind: TitleKind,
    answer: &Answer,
    name: &str,
) -> Option<usize> {
    let same_year = |group: &Group| match (group.year, answer.year) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 1,
        // Movies of one name are too common to guess.
        (None, None) => true,
        _ => kind == TitleKind::Show,
    };
    // How many of its files are in a title that fits.
    let files_in = |group: &Group, fits: &dyn Fn(&Known) -> bool| {
        // Files placed here just now are no clue.
        let own = group.files.iter().filter(|(_, e)| e.said.is_none());
        own.filter_map(|(_, e)| e.known.as_ref())
            .filter_map(|known| titles.get(&known.title_id))
            .filter(|title| title.kind == kind.as_str() && fits(title))
            .count()
    };
    let score = |group: &Group| -> usize {
        let named = (group.name_key == name || normalize(&group.title) == name) && same_year(group);
        match answer.tmdb_id {
            Some(id) => {
                let same = files_in(group, &|title| title.tmdb_id == Some(id));
                let other = files_in(group, &|title| title.tmdb_id.is_some());
                same + usize::from(named && other == 0)
            }
            None => {
                let same = files_in(group, &|title| title.name.as_deref() == Some(name));
                let same = if same_year(group) { same } else { 0 };
                same + if named { group.files.len() } else { 0 }
            }
        }
    };
    groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.kind == kind)
        .map(|(index, group)| (score(group), index))
        .filter(|(score, _)| *score > 0)
        .max_by_key(|(score, index)| (*score, std::cmp::Reverse(*index)))
        .map(|(_, index)| index)
}

/// A name key that no other title of this kind has.
fn free_name(
    taken: &mut HashSet<(TitleKind, String)>,
    kind: TitleKind,
    name: &str,
    year: Option<u16>,
) -> String {
    let with_year = year.map(|year| format!("{name} {year}"));
    let plain = (kind == TitleKind::Show || year.is_none()).then(|| name.to_string());
    let numbered = (2..).map(|number| format!("{name} #{number}"));
    let mut names = plain.into_iter().chain(with_year).chain(numbered);
    names
        .find(|name| taken.insert((kind, name.clone())))
        .unwrap_or_default()
}

/// Puts the chosen TMDB entry on the titles that the files are in now.
pub fn settle(tx: &Transaction<'_>, chosen: &[(String, Option<i64>)]) -> AppResult<()> {
    for (path, tmdb_id) in chosen {
        let title_id: i64 = tx.query_row(
            "SELECT title_id FROM files WHERE path = ?1",
            [path],
            |row| row.get(0),
        )?;
        let Some(tmdb_id) = tmdb_id else {
            // Named by hand. There is nothing more to ask about it.
            tx.execute(
                "UPDATE titles SET reviewed = 1, doubt = NULL
                 WHERE id = ?1 AND NOT EXISTS (
                   SELECT 1 FROM files f WHERE f.title_id = ?1 AND f.missing = 0
                     AND f.path NOT IN (SELECT path FROM file_answers))",
                [title_id],
            )?;
            continue;
        };
        let replaced = tx.execute(
            "UPDATE titles SET tmdb_id = ?2, match_locked = 1, doubt = NULL, fetched_at = NULL,
               metadata_json = NULL, poster_path = NULL, backdrop_path = NULL
             WHERE id = ?1 AND tmdb_id IS NOT ?2",
            params![title_id, tmdb_id],
        )?;
        if replaced > 0 {
            tx.execute("DELETE FROM episode_meta WHERE title_id = ?1", [title_id])?;
        } else {
            tx.execute(
                "UPDATE titles SET match_locked = 1, doubt = NULL WHERE id = ?1",
                [title_id],
            )?;
        }
    }
    Ok(())
}
