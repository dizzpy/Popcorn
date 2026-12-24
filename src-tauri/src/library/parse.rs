//! Turns a video file path into a guess about what it is. Pure, no I/O.
//!
//! The file name is the main clue. Folders only fill in what it leaves out.

use std::path::{Component, Path};
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::names::{
    before_first_tag, before_tags, clean, has_tag, is_only_tags, pattern, plain_letters, same_name,
    split_title, strip_wrapping,
};

const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "mov", "avi", "webm", "ts", "m2ts", "wmv", "flv", "mpg", "mpeg",
];
const SAMPLE_MAX_BYTES: u64 = 200 * 1024 * 1024;
const FIRST_SEASON: u32 = 1;
const MIN_EPISODE_NAME: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedMedia {
    Movie {
        title: String,
        year: Option<u16>,
    },
    Episode {
        show: String,
        year: Option<u16>,
        season: u32,
        episode: u32,
    },
}

/// `S01E02`, `s1 ep 2`, `S01 - E02`, `Season 1 Episode 2`, `S2019E05`.
static SEASON_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:^|[^a-z0-9])(?:s|(?:season|series|saison|staffel|temporada|stagione)[ ._-]*)(\d{1,2}|(?:19|20)\d{2})[ ._,x-]*(?:episode|ep|e)[ ._-]*(\d{1,4})(?:[ ._-]?e\d{1,4})*(?:v\d|[a-d])?(?:$|[^a-z0-9])",
    )
});
/// `ShowNameS01E02`. The capitals matter here.
static GLUED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"[a-z0-9](S(\d{2})E(\d{2,3}))(?:$|[^a-zA-Z0-9])"));
/// `1x02`, `1 x 02` and `1 × 2`.
static CROSS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:^|[^a-z0-9])(\d{1,2})(?:x(\d{2,3})| x (\d{2,3})| ?× ?(\d{1,3}))(?:$|[^a-z0-9])",
    )
});
/// `E02`, `Ep 2` and `Episode 2`, without a season.
static EPISODE_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)(?:^|[^a-z0-9])(?:(?:episode|ep)[ ._-]*|e)(\d{1,4})(?:v\d)?(?:$|[^a-z0-9])")
});
/// `- 05` after a name.
static DASH_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)[ ._]+-[ ._]+(\d{1,4})(?:v\d)?(?:$|[ ._]+-[ ._]|[ ._]*[\[\(]|[ ._]*$)")
});
static LAST_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)[ ._-]+(\d{1,3})(?:v\d)?(?:$|[ ._]+-[ ._]|[ ._]*[\[\(]|[ ._]+$)")
});
static FIRST_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(?:(?:part|pt|chapter)[ ._-]*)?(\d{1,3})(?:v\d)?(?:$|[ ._]*-|[ ._])")
});
static RELEASE_GROUP: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*\[[^\]]+\]"));

/// `Season 1`, `S01`, `Season 1 2008 (Episodes 1 - 13)`, `Specials`.
static SEASON_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:(?:season|series|saison|staffel|temporada|stagione)[ ._-]*(\d{1,2})|s(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)[ ._-]season|season[ ._-](one|two|three|four|five|six|seven|eight|nine|ten)|(specials?))(?:$|[^a-z0-9])",
    )
});
/// `Show Season 2` and `Show.S02.1080p`.
static NAMED_SEASON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(.*[^ ._(\[-])[ ._(\[-]+(?:(?:season|saison|staffel|temporada|stagione)[ ._-]*(\d{1,2})|s(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)[ ._-]season)(?:$|[^a-z0-9])",
    )
});
/// Folders inside a season or a movie that say nothing about it.
static INNER_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(?:(?:dis[ck]|cd|dvd)[ ._-]*\d{1,2}|extras?|featurettes?|bonus|videos?)$")
});

const NUMBER_WORDS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];
/// The movies of this series are numbered as episodes.
static EPISODE_MOVIES: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^star[ ._-]?wars\b"));
/// Names that say nothing: the folder knows better.
static NO_NAME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^(?:movie|video|film|main|feature|title|untitled)$"));
/// `abc-movie-1080p`, inside a folder with the full name.
static SHORT_RELEASE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[a-z0-9]+-[a-z0-9.-]+$"));
static CAMERA: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^(?:img|dsc[nf]?|vid|mvi|pxl|gopr|gx)[_-]?\d+"));

pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(is_video_extension)
}

fn is_video_extension(ext: &str) -> bool {
    VIDEO_EXTENSIONS.iter().any(|v| ext.eq_ignore_ascii_case(v))
}

/// Hidden files (including `._*` AppleDouble files) and small samples.
pub fn is_ignored(file_name: &str, size: u64) -> bool {
    file_name.starts_with('.')
        || (size < SAMPLE_MAX_BYTES && file_name.to_ascii_lowercase().contains("sample"))
}

/// `path` should start at the chosen media folder (inclusive), so that folder
/// names can be used to find the show name.
pub fn parse(path: &Path) -> Option<ParsedMedia> {
    if !is_video(path) {
        return None;
    }
    let stem = plain_letters(path.file_stem()?.to_str()?);
    let stem = strip_wrapping(without_extensions(&stem));
    let folders: Vec<String> = path
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter_map(|c| match c {
                    Component::Normal(name) => name.to_str().map(plain_letters),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();

    let found = numbered(stem)
        .or_else(|| episode_only(stem, &folders))
        .or_else(|| number_in_season(stem, &folders))
        .or_else(|| number_after_name(stem, &folders));
    Some(match found {
        Some(marker) => episode_of(marker, &folders),
        None => movie_of(stem, &folders),
    })
}

/// The name of an episode, if it stands behind the number: `S01E02 - The Door`.
pub fn episode_name(path: &Path) -> Option<String> {
    let stem = plain_letters(path.file_stem()?.to_str()?);
    let stem = strip_wrapping(without_extensions(&stem));
    let found = SEASON_EPISODE
        .find(stem)
        .or_else(|| CROSS.find(stem))
        .or_else(|| EPISODE_ONLY.find(stem))
        .or_else(|| FIRST_NUMBER.find(stem))?;
    let rest = &stem[found.end()..];
    if clean(before_first_tag(rest)).is_empty() {
        return None;
    }
    let (name, _) = split_title(rest);
    let name = name.trim_start_matches([' ', '·', '•']).to_string();
    // Short leftovers such as `v2` are no names.
    (name.chars().filter(|c| c.is_alphabetic()).count() >= MIN_EPISODE_NAME).then_some(name)
}

/// The movie named by the folder, if the file names another one: `Skull.2022`
/// in `Prey (2022)`.
pub fn other_movie_in_folder(path: &Path) -> Option<String> {
    let folder = plain_letters(path.parent()?.file_name()?.to_str()?);
    let (named, folder_year) = split_title(&folder);
    let folder_year = folder_year?;
    let stem = plain_letters(path.file_stem()?.to_str()?);
    let (title, year) = split_title(without_extensions(&stem));
    let short = |name: &str| -> String {
        let letters = name.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let (a, b) = (short(&named), short(&title));
    let related = a.is_empty() || b.is_empty() || a.contains(&b) || b.contains(&a);
    let same_year = year.is_none_or(|year| year.abs_diff(folder_year) <= 1);
    (!related || !same_year).then_some(named)
}

/// The show and season of a file that must be an episode, because it is in a
/// season folder, but does not say which one.
pub fn unnumbered_episode(path: &Path) -> Option<(String, u32)> {
    let Some(ParsedMedia::Movie { year: None, .. }) = parse(path) else {
        return None;
    };
    let folders: Vec<String> = path
        .parent()?
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(plain_letters))
        .collect();
    let season = season_in(folders.last()?)?;
    Some((show_folder(&folders)?.0, season))
}

/// `Name.mp4.mkv` is still just `Name`.
fn without_extensions(mut stem: &str) -> &str {
    while let Some((rest, ext)) = stem.rsplit_once('.') {
        if rest.is_empty() || !is_video_extension(ext) {
            break;
        }
        stem = rest;
    }
    stem
}

/// What a file name says about its episode.
struct Marker<'a> {
    /// The text in front of the number, usually the name of the show.
    before: &'a str,
    season: Option<u32>,
    episode: u32,
}

/// Season and episode are both in the name.
fn numbered(stem: &str) -> Option<Marker<'_>> {
    if let Some(c) = SEASON_EPISODE.captures(stem) {
        return Some(Marker {
            before: &stem[..c.get(0)?.start()],
            season: c[1].parse().ok(),
            episode: c[2].parse().ok()?,
        });
    }
    if let Some(c) = GLUED.captures(stem) {
        return Some(Marker {
            before: &stem[..c.get(1)?.start()],
            season: c[2].parse().ok(),
            episode: c[3].parse().ok()?,
        });
    }
    let c = CROSS.captures(stem)?;
    let episode = c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4))?.as_str();
    let before = &stem[..c.get(0)?.start()];
    // `5.1x264` is an audio layout followed by a codec, and `10x10 (2018)` a movie.
    let is_codec = matches!(episode, "264" | "265");
    let is_movie = clean(before).is_empty() && c[1] == *episode && split_title(stem).1.is_some();
    (!is_codec && !is_movie).then_some(Marker {
        before,
        season: c[1].parse().ok(),
        episode: episode.parse().ok()?,
    })
}

fn episode_only<'a>(stem: &'a str, folders: &[String]) -> Option<Marker<'a>> {
    if EPISODE_MOVIES.is_match(stem) {
        return None;
    }
    let c = EPISODE_ONLY.captures(stem)?;
    Some(Marker {
        before: &stem[..c.get(0)?.start()],
        season: folders.iter().rev().find_map(|f| season_in(f)),
        episode: c[1].parse().ok()?,
    })
}

/// `05 - Title` or `Show 05`, directly in a season folder.
fn number_in_season<'a>(stem: &'a str, folders: &[String]) -> Option<Marker<'a>> {
    let folder = folders.iter().rev().find(|f| !is_inner_folder(f))?;
    let season = season_in(folder)?;
    let show = show_folder(folders).map(|(show, _)| show);
    let name = before_tags(stem);
    let is_after_show = |c: &Captures<'_>| {
        let before = c.get(0).map_or("", |m| &name[..m.start()]);
        show.as_ref()
            .is_some_and(|show| same_name(&split_title(before).0, show))
    };
    // The name of the show comes first, because it can be a number itself.
    let c = DASH_NUMBER
        .captures(name)
        .filter(is_after_show)
        .or_else(|| LAST_NUMBER.captures(name).filter(is_after_show))
        .or_else(|| FIRST_NUMBER.captures(stem))
        .or_else(|| DASH_NUMBER.captures(name))?;
    Some(Marker {
        before: &stem[..c.get(0)?.start()],
        season: Some(season),
        episode: c[1].parse().ok()?,
    })
}

/// `[Group] Show - 05`, or `Show - 05` in a folder with the same name.
fn number_after_name<'a>(stem: &'a str, folders: &[String]) -> Option<Marker<'a>> {
    let stem = before_tags(stem);
    let c = DASH_NUMBER.captures(stem)?;
    let before = &stem[..c.get(0)?.start()];
    let number = &c[1];
    let is_year = number.len() == 4 && (number.starts_with("19") || number.starts_with("20"));
    let in_own_folder = || {
        let (name, _) = split_title(before);
        number.len() > 1 && show_folder(folders).is_some_and(|(show, _)| same_name(&name, &show))
    };
    let is_episode = !is_year && (RELEASE_GROUP.is_match(stem) || in_own_folder());
    is_episode.then_some(Marker {
        before,
        season: None,
        episode: number.parse().ok()?,
    })
}

/// Holds one season and says nothing about which show it is.
pub fn is_season_folder(name: &str) -> bool {
    SEASON_FOLDER.is_match(name.trim())
}

fn is_inner_folder(name: &str) -> bool {
    INNER_FOLDER.is_match(name.trim()) || is_only_tags(name)
}

fn season_in(folder: &str) -> Option<u32> {
    let folder = folder.trim();
    let Some(c) = SEASON_FOLDER.captures(folder) else {
        return split_season(folder).map(|(_, season)| season);
    };
    if let Some(word) = c.get(4) {
        let word = word.as_str().to_ascii_lowercase();
        let index = NUMBER_WORDS.iter().position(|w| *w == word)?;
        return u32::try_from(index + 1).ok();
    }
    match c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)) {
        Some(number) => number.as_str().parse().ok(),
        None => Some(0), // "Specials"
    }
}

/// Splits `Show Season 2` into its name and the season.
fn split_season(name: &str) -> Option<(&str, u32)> {
    let c = NAMED_SEASON.captures(name)?;
    let number = c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4))?;
    Some((c.get(1)?.as_str(), number.as_str().parse().ok()?))
}

/// The title and year in the nearest folder that names a show.
fn show_folder(folders: &[String]) -> Option<(String, Option<u16>)> {
    folders
        .iter()
        .rev()
        .filter(|f| !is_season_folder(f) && !is_inner_folder(f))
        .map(|f| split_title(split_season(f).map_or(f.as_str(), |(name, _)| name)))
        .find(|(title, _)| !title.is_empty())
}

fn episode_of(marker: Marker<'_>, folders: &[String]) -> ParsedMedia {
    let (before, named_season) = match split_season(marker.before) {
        Some((name, season)) => (name, Some(season)),
        None => (marker.before, None),
    };
    let (mut show, mut year) = split_title(before);
    if show.is_empty() {
        (show, year) = show_folder(folders).unwrap_or_default();
    } else if year.is_none() {
        // `Show (2005)/Season 1/Show S01E01`
        year = folders
            .iter()
            .rev()
            .map(|f| split_title(f))
            .find(|(title, _)| same_name(title, &show))
            .and_then(|(_, year)| year);
    }
    if show.is_empty() {
        show = "Unknown Show".to_string();
    }
    ParsedMedia::Episode {
        show,
        year,
        season: marker.season.or(named_season).unwrap_or(FIRST_SEASON),
        episode: marker.episode,
    }
}

fn movie_of(stem: &str, folders: &[String]) -> ParsedMedia {
    if CAMERA.is_match(stem) {
        return ParsedMedia::Movie {
            title: clean(stem),
            year: None,
        };
    }
    let (mut title, mut year) = split_title(stem);
    if title.is_empty() {
        title = stem.to_string();
    }
    let folder = folders.iter().rev().find(|f| !is_inner_folder(f));
    if let (None, Some(folder)) = (year, folder) {
        let (folder_title, folder_year) = split_title(folder);
        // The media folder itself is no title.
        let no_name = NO_NAME.is_match(&title) && folders.len() > 1;
        let short = folder_year.is_some() && has_tag(folder) && SHORT_RELEASE.is_match(stem);
        if !folder_title.is_empty() && (no_name || short || same_name(&title, &folder_title)) {
            year = folder_year;
            if no_name || short {
                title = folder_title;
            }
        }
    }
    ParsedMedia::Movie { title, year }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie(title: &str, year: impl Into<Option<u16>>) -> Option<ParsedMedia> {
        Some(ParsedMedia::Movie {
            title: title.into(),
            year: year.into(),
        })
    }

    fn episode(show: &str, season: u32, episode: u32) -> Option<ParsedMedia> {
        episode_in(show, None, season, episode)
    }

    fn episode_in(show: &str, year: Option<u16>, season: u32, episode: u32) -> Option<ParsedMedia> {
        Some(ParsedMedia::Episode {
            show: show.into(),
            year,
            season,
            episode,
        })
    }

    fn check(cases: &[(&str, Option<ParsedMedia>)]) {
        for (input, expected) in cases {
            assert_eq!(&parse(Path::new(input)), expected, "input: {input}");
        }
    }

    #[test]
    fn required_movies() {
        check(&[
            ("Movie.Title.2025.mp4", movie("Movie Title", 2025)),
            (
                "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv",
                movie("The Matrix", 1999),
            ),
            (
                "Dune Part Two (2024) [2160p] [HDR].mkv",
                movie("Dune Part Two", 2024),
            ),
        ]);
    }

    #[test]
    fn required_episodes() {
        check(&[
            ("Show.S01E01.mkv", episode("Show", 1, 1)),
            ("Show_S02E10.mkv", episode("Show", 2, 10)),
            ("Show.1x02.mkv", episode("Show", 1, 2)),
            (
                "Cyberpunk_Edgerunners_S01E01.mkv",
                episode("Cyberpunk Edgerunners", 1, 1),
            ),
            ("Show/Season 1/Episode 01.mkv", episode("Show", 1, 1)),
            ("Show/S01/01 - Pilot.mkv", episode("Show", 1, 1)),
            (
                "Breaking.Bad.S05E14.Ozymandias.720p.mkv",
                episode("Breaking Bad", 5, 14),
            ),
        ]);
    }

    #[test]
    fn more_episode_forms() {
        check(&[
            ("show.s1e1.mkv", episode("Show", 1, 1)),
            (
                "@Uploader_My_Show_S05E09_720p.mkv",
                episode("My Show", 5, 9),
            ),
            ("@Uploader My Show S04E01.mkv", episode("My Show", 4, 1)),
            ("[@Uploader] My Show S04E02.mkv", episode("My Show", 4, 2)),
            ("Show.S01.E03.mkv", episode("Show", 1, 3)),
            ("Show S01 E04.mkv", episode("Show", 1, 4)),
            ("Show.S01E05E06.mkv", episode("Show", 1, 5)),
            ("Show/Season 01/05.mkv", episode("Show", 1, 5)),
            ("Show/Specials/02.mkv", episode("Show", 0, 2)),
            ("Media/Dark/Season 2/S02E03.mkv", episode("Dark", 2, 3)),
            (
                "The.Flash.2014.S01E01.mkv",
                episode_in("The Flash", Some(2014), 1, 1),
            ),
            (
                "Doctor Who (2005)/Season 1/Episode 2.mkv",
                episode_in("Doctor Who", Some(2005), 1, 2),
            ),
        ]);
    }

    #[test]
    fn tricky_movies() {
        check(&[
            (
                "2001.A.Space.Odyssey.1968.1080p.mkv",
                movie("2001 A Space Odyssey", 1968),
            ),
            ("1917.2019.mkv", movie("1917", 2019)),
            ("@Uploader.Heat.1995.mkv", movie("Heat", 1995)),
            ("@Home.mkv", movie("@Home", None)),
            ("2012.mkv", movie("2012", None)),
            ("Spider-Man.mkv", movie("Spider-Man", None)),
            ("some_home_video.mov", movie("Some Home Video", None)),
            ("THE THING [1982].mkv", movie("The Thing", 1982)),
            (
                "Heat.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                movie("Heat", None),
            ),
            (
                "(500) Days of Summer (2009).mkv",
                movie("(500) Days of Summer", 2009),
            ),
            ("Alien (Directors Cut) (1979).mkv", movie("Alien", 1979)),
            ("Wide.1920x1080.mkv", movie("Wide 1920x1080", None)),
        ]);
    }

    #[test]
    fn episode_names() {
        for (file, name) in [
            (
                "Show S01E09 The Long Way Home.mkv",
                Some("The Long Way Home"),
            ),
            ("Show.S01.E09.The.Door.1080p.WEB-DL.mkv", Some("The Door")),
            ("Show S01 E09 · Last One.mkv", Some("Last One")),
            ("09 - The Door.mkv", Some("The Door")),
            ("Show.S01E09.1080p.WEB-DL.x264-GRP.mkv", None),
            ("Show S01E09.mkv", None),
        ] {
            assert_eq!(episode_name(Path::new(file)).as_deref(), name, "{file}");
        }
    }

    #[test]
    fn a_folder_can_name_another_movie() {
        let found = |path| other_movie_in_folder(Path::new(path));
        let hunt = Some("Hunt".to_string());
        assert_eq!(found("Movies/Hunt (2022)/Skull.2022.1080p.mkv"), hunt);
        assert_eq!(found("Movies/Hunt (2022)/Hunt.1987.mkv"), hunt);
        assert_eq!(found("Movies/Hunt (2022)/The.Hunt.2022.1080p.mkv"), None);
        assert_eq!(found("Movies/Hunt (2022)/hunt.mkv"), None);
        assert_eq!(found("Movies/Hunt (2022)/Hunt.2021.mkv"), None);
        assert_eq!(found("Movies/Action/Skull.2022.mkv"), None);
    }

    #[test]
    fn episodes_without_a_number_are_noticed() {
        let found = |path| unnumbered_episode(Path::new(path));
        let show = Some(("Show".to_string(), 2));
        assert_eq!(found("TV/Show/Season 2/The Door.mkv"), show);
        assert_eq!(found("TV/Show/Season 2/The Door 2019.mkv"), None);
        assert_eq!(found("TV/Show/Season 2/Extras/The Door.mkv"), None);
        assert_eq!(found("TV/Show/Season 2/02 - The Door.mkv"), None);
        assert_eq!(found("Movies/The Door.mkv"), None);
    }

    #[test]
    fn every_way_to_name_a_file() {
        let or_dash = |year: Option<u16>| year.map_or("-".to_string(), |y| y.to_string());
        let mut wrong = Vec::new();
        for line in include_str!("naming_cases.txt").lines() {
            let case = line.split_once(" => ").filter(|_| !line.starts_with('#'));
            let Some((path, expected)) = case else {
                continue;
            };
            let found = match parse(Path::new(path)) {
                Some(ParsedMedia::Movie { title, year }) => format!("M|{title}|{}", or_dash(year)),
                Some(ParsedMedia::Episode {
                    show,
                    year,
                    season,
                    episode,
                }) => format!("E|{show}|{}|{season}|{episode}", or_dash(year)),
                None => "nothing".to_string(),
            };
            if found != expected {
                wrong.push(format!("{path}\n  expected {expected}\n  found    {found}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn non_video_files_are_skipped() {
        check(&[("notes.txt", None), ("Movie.2020.srt", None)]);
    }

    #[test]
    fn ignored_files() {
        assert!(is_ignored(".hidden.mkv", 5_000_000_000));
        assert!(is_ignored("._Movie.mkv", 4096));
        assert!(is_ignored("movie-sample.mkv", 30 * 1024 * 1024));
        assert!(!is_ignored("The Sample (2020).mkv", SAMPLE_MAX_BYTES));
        assert!(!is_ignored("Movie.mkv", 10));
    }
}
