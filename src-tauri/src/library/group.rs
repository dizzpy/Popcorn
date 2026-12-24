//! Groups parsed files into movies and shows. Pure, no I/O.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::parse::ParsedMedia;
use super::shows::find_shows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TitleKind {
    Movie,
    Show,
}

impl TitleKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Show => "show",
        }
    }
}

/// What a single file belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub kind: TitleKind,
    pub name_key: String,
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TitleGroup<T> {
    pub kind: TitleKind,
    pub name_key: String,
    pub title: String,
    pub year: Option<u16>,
    /// Sorted by season, then episode.
    pub files: Vec<(Identity, T)>,
}

/// Lowercase words only, so punctuation and casing never split a show in two.
pub fn normalize(name: &str) -> String {
    let unified = name
        .to_lowercase()
        .replace('&', " and ")
        .replace(['\'', '’'], "");
    unified
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn identify(media: &ParsedMedia) -> Identity {
    match media {
        ParsedMedia::Movie { title, year } => {
            let mut name_key = normalize(title);
            if let Some(year) = year {
                name_key = format!("{name_key} {year}");
            }
            Identity {
                kind: TitleKind::Movie,
                name_key,
                title: title.clone(),
                year: *year,
                season: None,
                episode: None,
            }
        }
        ParsedMedia::Episode {
            show,
            year,
            season,
            episode,
        } => Identity {
            kind: TitleKind::Show,
            name_key: normalize(show),
            title: show.clone(),
            year: *year,
            season: Some(*season),
            episode: Some(*episode),
        },
    }
}

/// Movies with the same name and year become one title, whatever folder they
/// are in. For shows see `shows.rs`. The first file seen decides how a name is
/// written.
///
/// The path is the one the file was parsed from.
pub fn group<T>(items: impl IntoIterator<Item = (ParsedMedia, PathBuf, T)>) -> Vec<TitleGroup<T>> {
    let mut movies: BTreeMap<String, TitleGroup<T>> = BTreeMap::new();
    let mut episodes = Vec::new();
    let mut payloads = Vec::new();
    for (media, path, payload) in items {
        let identity = identify(&media);
        if identity.kind == TitleKind::Show {
            episodes.push((identity, path));
            payloads.push(Some(payload));
            continue;
        }
        movies
            .entry(identity.name_key.clone())
            .or_insert_with(|| TitleGroup {
                kind: identity.kind,
                name_key: identity.name_key.clone(),
                title: identity.title.clone(),
                year: identity.year,
                files: Vec::new(),
            })
            .files
            .push((identity, payload));
    }

    let borrowed: Vec<_> = episodes
        .iter()
        .map(|(identity, path)| (identity.clone(), path.as_path()))
        .collect();
    let mut result: Vec<_> = movies.into_values().collect();
    for show in find_shows(&borrowed) {
        let mut files: Vec<_> = show
            .items
            .iter()
            .filter_map(|&item| Some((episodes[item].0.clone(), payloads[item].take()?)))
            .collect();
        files.sort_by_key(|(id, _)| (id.season, id.episode));
        result.push(TitleGroup {
            kind: TitleKind::Show,
            name_key: show.name_key,
            title: show.title,
            year: show.year,
            files,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::library::parse::parse;

    fn grouped(paths: &[&'static str]) -> Vec<TitleGroup<&'static str>> {
        group(
            paths
                .iter()
                .filter_map(|p| parse(Path::new(p)).map(|media| (media, PathBuf::from(p), *p))),
        )
    }

    #[test]
    fn episodes_across_folders_become_one_show() {
        let titles = grouped(&[
            "A/Breaking.Bad.S01E01.mkv",
            "B/breaking bad/Season 2/Episode 01.mkv",
            "C/Breaking_Bad_1x02.mkv",
        ]);
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].title, "Breaking Bad");
        assert_eq!(titles[0].files.len(), 3);
    }

    /// Each show as its key and its number of files.
    fn shows(paths: &[&'static str]) -> Vec<(String, usize)> {
        grouped(paths)
            .into_iter()
            .map(|title| (title.name_key, title.files.len()))
            .collect()
    }

    fn found(expected: &[(&str, usize)]) -> Vec<(String, usize)> {
        expected.iter().map(|(k, n)| (k.to_string(), *n)).collect()
    }

    #[test]
    fn an_uploader_tag_does_not_split_a_show() {
        let paths = [
            "TV/My Show/Season 03/My.Show.S03E01.mkv",
            "TV/My Show/Season 04/@Uploader My Show S04E01.mkv",
        ];
        assert_eq!(shows(&paths), found(&[("my show", 2)]));
    }

    #[test]
    fn seasons_side_by_side_are_one_show() {
        let paths = [
            "TV/My Show/Season 01/My Show Classic S01E01.mkv",
            "TV/My Show/Season 02 (Episodes 14 - 26)/My.Show.S02E01.mkv",
            "TV/My Show/Season 02 (Episodes 14 - 26)/My.Show.S02E02.mkv",
        ];
        assert_eq!(shows(&paths), found(&[("my show", 3)]));
    }

    #[test]
    fn different_shows_in_one_folder_stay_apart() {
        let paths = [
            "TV/My Show S01E01.mkv",
            "TV/My Show Omega S02E01.mkv",
            "TV/Season 1/Other S01E01.mkv",
            "TV/Season 2/Another S02E01.mkv",
        ];
        assert_eq!(shows(&paths).len(), 4);
    }

    #[test]
    fn a_reboot_is_not_the_original() {
        let paths = [
            "TV/My Show/Classic/Season 01/My Show Classic S01E01.mkv",
            "TV/My Show/Classic/Season 02/My.Show.S02E01.mkv",
            "TV/My Show/Classic/Season 02/My.Show.S02E02.mkv",
            "TV/My Show/Reboot/Season 01/My.Show.Reboot.S01E01.mkv",
            "TV/My Show/Reboot/Season 02/My.Show.2016.S02E01.mkv",
            "TV/My Show/Reboot/Season 02/My.Show.2016.S02E02.mkv",
        ];
        assert_eq!(
            shows(&paths),
            found(&[("my show classic", 3), ("my show 2016", 3)])
        );
        // The years alone are enough, even in one folder.
        let paths = [
            "TV/My.Show.1978.S01E01.mkv",
            "TV/My.Show.2003.S01E01.mkv",
            "TV/My.Show.2003.S01E02.mkv",
        ];
        assert_eq!(
            shows(&paths),
            found(&[("my show 1978", 1), ("my show 2003", 2)])
        );
    }

    #[test]
    fn a_vague_name_follows_its_folder() {
        let paths = [
            "TV/My Show/Classic/Season 1/My Show S01E01.mkv",
            "TV/My Show/Omega Force/Season 1/My Show Omega Force S01E01.mkv",
            "TV/My Show/Omega Force/Season 1/My Show Omega Force S01E02.mkv",
            "TV/My Show/Omega Force/new/My_Show_Ep_3.mkv",
        ];
        assert_eq!(
            shows(&paths),
            found(&[("my show", 1), ("my show omega force", 3)])
        );
    }

    #[test]
    fn a_second_copy_is_not_another_show() {
        let paths = [
            "Cartoons/My Show/Season 1/My.Show.S01E01.720p.mkv",
            "TV/My Show/Season 1/My.Show.S01E01.1080p.mkv",
            "TV/My Show/Season 1/My.Show.2013.S01E01.mkv",
            "New/My.Show.2014.S01E01.mkv",
        ];
        assert_eq!(shows(&paths), found(&[("my show", 4)]));
    }

    #[test]
    fn seasons_and_episodes_sort_numerically() {
        let titles = grouped(&[
            "Show.S10E01.mkv",
            "Show.S02E10.mkv",
            "Show.S02E09.mkv",
            "Show.S01E01.mkv",
        ]);
        let order: Vec<_> = titles[0].files.iter().map(|(_, path)| *path).collect();
        assert_eq!(
            order,
            [
                "Show.S01E01.mkv",
                "Show.S02E09.mkv",
                "Show.S02E10.mkv",
                "Show.S10E01.mkv"
            ]
        );
    }

    #[test]
    fn movies_with_different_years_stay_apart() {
        let titles = grouped(&["Dune.1984.mkv", "Dune.2021.mkv", "dune (2021).mp4"]);
        assert_eq!(titles.len(), 2);
    }

    #[test]
    fn normalize_ignores_punctuation() {
        assert_eq!(
            normalize("Marvel's Agents of S.H.I.E.L.D."),
            "marvels agents of s h i e l d"
        );
        assert_eq!(normalize("Law & Order"), normalize("law and order"));
    }
}
