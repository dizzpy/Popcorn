//! Brings the titles in the database in line with how the files are grouped.
//!
//! A group keeps the title that most of its files already have, so posters,
//! manual matches and player choices stay when files are grouped differently.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{params, Transaction};

use super::group::{Identity, TitleGroup};
use super::scan::FoundFile;
use crate::db::join;
use crate::error::AppResult;
use crate::tmdb::metadata::Metadata;

/// What the database says about a file.
#[derive(Debug, Clone)]
pub struct KnownFile {
    pub id: i64,
    pub title_id: i64,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub size: i64,
    pub mtime: i64,
    pub missing: bool,
}

#[derive(Debug)]
pub struct Entry {
    pub file: FoundFile,
    pub known: Option<KnownFile>,
    /// New, changed or back again.
    pub changed: bool,
    pub said: Option<Said>,
}

/// The user said what the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said {
    pub tmdb_id: Option<i64>,
}

#[derive(Debug)]
struct Title {
    kind: String,
    name_key: String,
    locked: bool,
    tmdb_id: Option<i64>,
}

type Group = TitleGroup<Entry>;

/// Returns how many unchanged files now belong somewhere else.
pub fn assign(tx: &Transaction<'_>, groups: &[Group], now: i64) -> AppResult<usize> {
    let titles = load_titles(tx)?;
    let joined = load_joined(tx)?;

    // Joined titles keep going to the title they were joined into.
    let mut targets: Vec<Option<i64>> = groups
        .iter()
        .map(|group| {
            joined
                .get(&(group.kind.as_str().to_string(), group.name_key.clone()))
                .copied()
        })
        .collect();
    let follows: Vec<bool> = targets.iter().map(Option::is_some).collect();
    claim_titles(groups, &titles, &mut targets);

    rename(tx, groups, &titles, &targets, &follows)?;
    let mut moved = 0;
    // Where the files of a title went, and how many.
    let mut moves: BTreeMap<i64, BTreeMap<i64, usize>> = BTreeMap::new();
    for (group, target) in groups.iter().zip(&targets) {
        let title_id = match target {
            Some(id) => *id,
            None => insert_title(tx, group)?,
        };
        let mut gained = false;
        for (identity, entry) in &group.files {
            let settled = entry.known.as_ref().is_some_and(|known| {
                known.title_id == title_id
                    && known.season == identity.season
                    && known.episode == identity.episode
            });
            if settled && !entry.changed {
                continue;
            }
            write_file(tx, title_id, identity, &entry.file, now)?;
            if let Some(known) = &entry.known {
                // An answer is about one file, not about its old title.
                if known.title_id != title_id && entry.said.is_none() {
                    let to = moves.entry(known.title_id).or_default();
                    *to.entry(title_id).or_default() += 1;
                }
                if !settled {
                    gained = true;
                    moved += usize::from(!entry.changed);
                }
            }
        }
        if gained {
            // Its new episodes have no names or pictures yet.
            tx.execute(
                "UPDATE titles SET fetched_at = 0 WHERE id = ?1 AND fetched_at IS NOT NULL",
                [title_id],
            )?;
        }
    }
    retire(tx, &moves)?;
    Ok(moved)
}

/// Set if the group only has files that the user said something about.
fn said_of(group: &Group) -> Option<Said> {
    let all = group.files.iter().all(|(_, entry)| entry.said.is_some());
    group.files.first().filter(|_| all)?.1.said
}

/// Gives each group a title that exists, if one fits. The user's own matches
/// come first, then the title with the most files in common.
///
/// A file that was put somewhere by the user says nothing about the title it
/// was in before. A group of only such files takes a title that already is what
/// was said, and never that of other files.
fn claim_titles(groups: &[Group], titles: &HashMap<i64, Title>, targets: &mut [Option<i64>]) {
    let mut claims = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let said = said_of(group);
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for (_, entry) in &group.files {
            if let Some(known) = &entry.known {
                if entry.said.is_none() || said.is_some() {
                    *counts.entry(known.title_id).or_default() += 1;
                }
            }
        }
        for (id, count) in counts {
            let fits = |title: &&Title| {
                title.kind == group.kind.as_str()
                    && said.is_none_or(|said| match said.tmdb_id {
                        Some(tmdb_id) => title.tmdb_id == Some(tmdb_id),
                        None => title.name_key == group.name_key,
                    })
            };
            if let Some(title) = titles.get(&id).filter(fits) {
                claims.push((Reverse(title.locked), Reverse(count), index, id));
            }
        }
    }
    claims.sort_unstable();
    let mut taken = HashSet::new();
    for (_, _, index, id) in claims {
        if targets[index].is_none() && taken.insert(id) {
            targets[index] = Some(id);
        }
    }

    // New files of a title whose other files are away.
    let by_name: HashMap<(&str, &str), i64> = titles
        .iter()
        .map(|(id, title)| ((title.kind.as_str(), title.name_key.as_str()), *id))
        .collect();
    for (group, target) in groups.iter().zip(targets) {
        if target.is_none() {
            *target = by_name
                .get(&(group.kind.as_str(), group.name_key.as_str()))
                .copied()
                .filter(|id| {
                    let other = said_of(group).and_then(|said| said.tmdb_id);
                    other.is_none() || titles.get(id).is_some_and(|t| t.tmdb_id == other)
                })
                .filter(|id| taken.insert(*id));
        }
    }
}

/// Puts the new names on the titles that are kept.
fn rename(
    tx: &Transaction<'_>,
    groups: &[Group],
    titles: &HashMap<i64, Title>,
    targets: &[Option<i64>],
    follows: &[bool],
) -> AppResult<()> {
    let wanted: HashSet<(&str, &str)> = groups
        .iter()
        .zip(follows)
        .filter(|(_, follows)| !**follows)
        .map(|(group, _)| (group.kind.as_str(), group.name_key.as_str()))
        .collect();
    // Names have to be unique at every moment, so they are all freed first.
    for (id, title) in titles {
        if wanted.contains(&(title.kind.as_str(), title.name_key.as_str())) {
            tx.execute("UPDATE titles SET name_key = '#' || id WHERE id = ?1", [id])?;
        }
    }
    let mut named = HashSet::new();
    for ((group, target), follows) in groups.iter().zip(targets).zip(follows) {
        let Some(id) = target.filter(|_| !*follows) else {
            continue;
        };
        named.insert(id);
        let same = titles
            .get(&id)
            .is_some_and(|title| title.name_key == group.name_key);
        tx.execute(
            "UPDATE titles SET name_key = ?2,
               guessed_title = CASE WHEN ?4 THEN guessed_title ELSE ?3 END,
               guessed_year = CASE WHEN ?4 THEN COALESCE(guessed_year, ?5) ELSE ?5 END
             WHERE id = ?1",
            params![id, group.name_key, group.title, same, group.year],
        )?;
        if !same {
            // The better name may find what the old one did not.
            tx.execute(
                "UPDATE titles SET fetched_at = NULL, matcher = 0
                 WHERE id = ?1 AND match_locked = 0 AND reviewed = 0
                   AND (tmdb_id IS NULL OR doubt IS NOT NULL)",
                [id],
            )?;
            forget_wrong_match(tx, id, group.year)?;
        }
    }
    // A title without files that had a name another one now has.
    for (id, title) in titles {
        if !named.contains(id) && wanted.contains(&(title.kind.as_str(), title.name_key.as_str())) {
            let heir = groups
                .iter()
                .zip(targets)
                .find(|(g, _)| g.kind.as_str() == title.kind && g.name_key == title.name_key)
                .and_then(|(_, target)| *target);
            if let Some(heir) = heir.filter(|_| !has_present_files(tx, *id).unwrap_or(true)) {
                join::absorb(tx, *id, heir)?;
            }
        }
    }
    Ok(())
}

fn has_present_files(tx: &Transaction<'_>, id: i64) -> AppResult<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM files WHERE title_id = ?1 AND missing = 0)",
        [id],
        |row| row.get(0),
    )?)
}

/// A show that turns out to be from another year is looked up again. Until
/// then it keeps the details it has.
fn forget_wrong_match(tx: &Transaction<'_>, id: i64, year: Option<u16>) -> AppResult<()> {
    let Some(year) = year else { return Ok(()) };
    let json: Option<String> = tx.query_row(
        "SELECT metadata_json FROM titles WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    let matched = json
        .and_then(|json| serde_json::from_str::<Metadata>(&json).ok())
        .and_then(|metadata| metadata.year);
    if matched.is_some_and(|matched| (matched - i64::from(year)).abs() > 1) {
        tx.execute(
            "UPDATE titles SET tmdb_id = NULL, fetched_at = NULL
             WHERE id = ?1 AND match_locked = 0 AND reviewed = 0",
            [id],
        )?;
    }
    Ok(())
}

/// Titles that lost all their files leave the rest to the one that got most.
fn retire(tx: &Transaction<'_>, moves: &BTreeMap<i64, BTreeMap<i64, usize>>) -> AppResult<()> {
    for (from, to) in moves {
        let heir = to.iter().max_by_key(|(id, count)| (**count, Reverse(**id)));
        if let Some((into, _)) = heir {
            let kinds: i64 = tx.query_row(
                "SELECT COUNT(DISTINCT kind) FROM titles WHERE id IN (?1, ?2)",
                [from, into],
                |row| row.get(0),
            )?;
            if kinds == 1 && !has_present_files(tx, *from)? {
                join::absorb(tx, *from, *into)?;
            }
        }
    }
    Ok(())
}

fn load_titles(tx: &Transaction<'_>) -> AppResult<HashMap<i64, Title>> {
    let mut statement = tx.prepare(
        "SELECT id, kind, name_key, match_locked OR reviewed, tmdb_id
         FROM titles",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            Title {
                kind: row.get(1)?,
                name_key: row.get(2)?,
                locked: row.get(3)?,
                tmdb_id: row.get(4)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_joined(tx: &Transaction<'_>) -> AppResult<HashMap<(String, String), i64>> {
    let mut statement = tx.prepare("SELECT kind, name_key, title_id FROM joined_titles")?;
    let rows = statement.query_map([], |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn insert_title(tx: &Transaction<'_>, group: &Group) -> AppResult<i64> {
    tx.execute(
        "INSERT INTO titles (kind, name_key, guessed_title, guessed_year)
         VALUES (?1, ?2, ?3, ?4)",
        params![group.kind.as_str(), group.name_key, group.title, group.year],
    )?;
    Ok(tx.last_insert_rowid())
}

fn write_file(
    tx: &Transaction<'_>,
    title_id: i64,
    identity: &Identity,
    file: &FoundFile,
    now: i64,
) -> AppResult<()> {
    tx.execute(
        "INSERT INTO files (path, title_id, season, episode, size, mtime, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (path) DO UPDATE SET
           title_id = excluded.title_id, season = excluded.season,
           episode = excluded.episode, size = excluded.size,
           mtime = excluded.mtime, missing = 0",
        params![
            file.path,
            title_id,
            identity.season,
            identity.episode,
            file.size,
            file.mtime,
            now
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
