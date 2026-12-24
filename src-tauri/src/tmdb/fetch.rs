//! The requests that turn a title into metadata and cached images. It never
//! touches the database.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::cache::{self, ImageCache, ImageKind};
use super::client::Client;
use super::matcher::{self, Doubt, Match, RemoteEpisode, SearchResult};
use super::metadata::Metadata;
use crate::db::metadata::Target;
use crate::error::{AppError, AppResult};
use crate::library::group::TitleKind;
use crate::library::names::same_name;

/// What the pipeline needs from TMDB, so that tests can stand in for it.
pub trait Api {
    fn get_json(&self, path: &str, query: &[(&str, &str)]) -> AppResult<Value>;
    fn download_image(&self, size: &str, remote: &str) -> AppResult<Vec<u8>>;
}

impl Api for Client {
    fn get_json(&self, path: &str, query: &[(&str, &str)]) -> AppResult<Value> {
        Client::get_json(self, path, query)
    }

    fn download_image(&self, size: &str, remote: &str) -> AppResult<Vec<u8>> {
        Client::download_image(self, size, remote)
    }
}

/// A poster or backdrop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Image {
    /// The local path.
    Cached(String),
    /// TMDB has none.
    Absent,
    /// It exists, but could not be fetched this time.
    Unavailable,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Episode {
    pub season: u32,
    pub episode: u32,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub still_path: Option<String>,
}

/// Everything there is to store about one match.
#[derive(Debug)]
pub struct Fetched {
    pub tmdb_id: i64,
    pub metadata: Metadata,
    /// The year of the newest episode of a show.
    pub last_year: Option<i64>,
    pub poster: Image,
    pub backdrop: Image,
    /// Only episodes that exist locally, with the numbers they have there.
    pub episodes: Vec<Episode>,
}

impl Fetched {
    /// What is still doubtful once everything about the match is known.
    pub fn doubt(&self, found: Option<Doubt>, target: &Target) -> Option<Doubt> {
        let found = found.filter(|doubt| {
            // The year may be that of a later season.
            let on_air = || {
                let year = target.guessed_year?;
                Some(self.metadata.year? <= year && year <= self.last_year?)
            };
            *doubt != Doubt::Year || on_air() != Some(true)
        });
        // Specials and new seasons aside, TMDB knows every season of a show.
        let last = self.metadata.seasons.iter().map(|s| s.number).max();
        let unknown_season =
            last.is_some_and(|last| target.episodes.iter().any(|e| e.season > last));
        found.or(unknown_season.then_some(Doubt::Seasons))
    }

    /// False if an important image should be tried again soon.
    pub fn is_complete(&self) -> bool {
        self.poster != Image::Unavailable && self.backdrop != Image::Unavailable
    }
}

/// An episode on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEpisode {
    pub season: u32,
    pub episode: u32,
    /// Its name, if the file has it.
    pub name: Option<String>,
}

/// One word alone fits far too many titles.
const SHORTEST_GUESS: usize = 2;
const MOST_GUESSES: usize = 6;

fn endpoint(kind: TitleKind) -> &'static str {
    match kind {
        TitleKind::Movie => "movie",
        TitleKind::Show => "tv",
    }
}

pub fn search(
    api: &impl Api,
    kind: TitleKind,
    query: &str,
    year: Option<i64>,
) -> AppResult<Vec<SearchResult>> {
    let path = format!("/search/{}", endpoint(kind));
    let year_param = match kind {
        TitleKind::Movie => "year",
        TitleKind::Show => "first_air_date_year",
    };
    let year = year.map(|year| year.to_string());
    let mut params = vec![("query", query)];
    if let Some(year) = &year {
        params.push((year_param, year));
    }
    let response = api.get_json(&path, &params)?;
    Ok(matcher::search_results(kind, &response))
}

/// The best match for a guessed title. If the year does not lead to a sure one,
/// it is dropped, and then tried as a part of the title: `Wonder Woman 1984`.
pub fn find_match(
    api: &impl Api,
    kind: TitleKind,
    title: &str,
    year: Option<i64>,
) -> AppResult<Option<Match>> {
    if let Some((name, country)) = matcher::split_country(title).filter(|_| kind == TitleKind::Show)
    {
        let mut results = search(api, kind, name, None)?;
        results.retain(|result| result.countries.iter().any(|code| code == country));
        let best = matcher::pick_best(&results, name, year);
        if best.is_some_and(|m| m.doubt.is_none()) {
            return Ok(best);
        }
    }
    let mut results = search(api, kind, title, year)?;
    let mut best = matcher::pick_best(&results, title, year);
    let is_sure = |best: &Option<Match>| best.is_some_and(|m| m.doubt.is_none());
    // Only the exact year is proof enough. Otherwise there may be a better one.
    let settled = |number| {
        is_sure(&best) && best.is_some_and(|found| matcher::is_from(&results, found, number))
    };
    if let Some(number) = year.filter(|number| !settled(*number)) {
        results.extend(search(api, kind, title, None)?);
        best = matcher::pick_best(&results, title, year);
        if is_sure(&best) {
            return Ok(best);
        }
        let longer = format!("{title} {number}");
        let results = search(api, kind, &longer, None)?;
        let whole = matcher::pick_best(&results, &longer, None);
        if is_sure(&whole) || best.is_none() {
            best = whole;
        }
    }
    match best {
        Some(best) => Ok(Some(best)),
        None => guess_shorter(api, kind, title, year),
    }
}

/// `Star Wars Episode 4 A New Hope` is only `Star Wars` on TMDB. What is found
/// by leaving words out is always in doubt.
fn guess_shorter(
    api: &impl Api,
    kind: TitleKind,
    title: &str,
    year: Option<i64>,
) -> AppResult<Option<Match>> {
    let words: Vec<&str> = title.split_whitespace().collect();
    for length in (SHORTEST_GUESS..words.len()).rev().take(MOST_GUESSES) {
        let shorter = words[..length].join(" ");
        let results = search(api, kind, &shorter, None)?;
        let found = matcher::pick_shorter(&results, &shorter, &words[length..], year);
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// Fetches a known TMDB entry. `local` lists the episodes on disk. A failed request fails the whole fetch; a failed image does not.
pub fn fetch(
    api: &impl Api,
    images: &ImageCache,
    kind: TitleKind,
    tmdb_id: i64,
    local: &[LocalEpisode],
) -> AppResult<Fetched> {
    let append = match kind {
        TitleKind::Movie => "credits,release_dates",
        TitleKind::Show => "credits",
    };
    let path = format!("/{}/{tmdb_id}", endpoint(kind));
    let response = api.get_json(&path, &[("append_to_response", append)])?;
    let details = matcher::details(kind, &response).ok_or_else(unreadable)?;

    let remote_episodes = match kind {
        TitleKind::Movie => Vec::new(),
        TitleKind::Show => local_episodes(api, tmdb_id, local, &details.metadata)?,
    };

    let mut downloader = Downloader {
        api,
        images,
        offline: false,
    };
    let poster = downloader.get(ImageKind::Poster, details.poster.as_deref());
    let backdrop = downloader.get(ImageKind::Backdrop, details.backdrop.as_deref());
    let mut metadata = details.metadata;
    for (member, remote) in metadata.cast.iter_mut().zip(&details.profiles) {
        member.profile_path = downloader.get(ImageKind::Profile, remote.as_deref()).path();
    }
    let episodes = remote_episodes
        .into_iter()
        .map(|(season, episode, remote)| Episode {
            season,
            episode,
            still_path: downloader
                .get(ImageKind::Still, remote.still.as_deref())
                .path(),
            name: remote.name,
            overview: remote.overview,
        })
        .collect();

    Ok(Fetched {
        tmdb_id,
        metadata,
        last_year: details.last_year,
        poster,
        backdrop,
        episodes,
    })
}

/// The error for a response that parses but is not what was asked for.
fn unreadable() -> AppError {
    AppError::BadData(serde::de::Error::custom("unexpected TMDB response"))
}

/// One request per season on disk. Seasons TMDB does not know are skipped.
///
/// Some releases number their episodes in another order. Then the name in the
/// file finds the right one, for which the other seasons may be needed too.
fn local_episodes(
    api: &impl Api,
    tmdb_id: i64,
    local: &[LocalEpisode],
    metadata: &Metadata,
) -> AppResult<Vec<(u32, u32, RemoteEpisode)>> {
    let load = |season: u32| -> AppResult<Vec<RemoteEpisode>> {
        match api.get_json(&format!("/tv/{tmdb_id}/season/{season}"), &[]) {
            Err(AppError::Tmdb(404)) => Ok(Vec::new()),
            response => Ok(matcher::episodes(&response?)),
        }
    };
    let mut seasons: BTreeMap<u32, Vec<RemoteEpisode>> = BTreeMap::new();
    for season in local.iter().map(|e| e.season).collect::<BTreeSet<_>>() {
        seasons.insert(season, load(season)?);
    }

    let is_named = |remote: &RemoteEpisode, name: &str| {
        remote.name.as_deref().is_some_and(|n| same_name(n, name))
    };
    let out_of_order = local.iter().any(|e| {
        e.name.as_deref().is_some_and(|name| {
            !seasons
                .values()
                .flatten()
                .any(|remote| is_named(remote, name))
        })
    });
    if out_of_order {
        for season in &metadata.seasons {
            if let Entry::Vacant(entry) = seasons.entry(season.number) {
                entry.insert(load(season.number)?);
            }
        }
    }

    let by_number = |e: &LocalEpisode| {
        seasons
            .get(&e.season)?
            .iter()
            .find(|remote| remote.number == e.episode)
    };
    let by_name = |e: &LocalEpisode| {
        let name = e.name.as_deref()?;
        let mut same = seasons.values().flatten().filter(|r| is_named(r, name));
        // Two episodes with this name prove nothing.
        same.next().filter(|_| same.next().is_none())
    };
    Ok(local
        .iter()
        .filter_map(|e| {
            let numbered = by_number(e);
            let right = |r: &&RemoteEpisode| e.name.as_deref().is_some_and(|n| is_named(r, n));
            let remote = numbered.filter(right).or_else(|| by_name(e)).or(numbered)?;
            Some((e.season, e.episode, remote.clone()))
        })
        .collect())
}

struct Downloader<'a, A: Api> {
    api: &'a A,
    images: &'a ImageCache,
    /// Set after a network failure, so the remaining images are not each tried.
    offline: bool,
}

impl<A: Api> Downloader<'_, A> {
    fn get(&mut self, kind: ImageKind, remote: Option<&str>) -> Image {
        let Some((remote, name)) = remote.and_then(|r| Some((r, cache::file_name(r)?))) else {
            return Image::Absent;
        };
        let result = self.images.fetch(kind, name, || {
            if self.offline {
                Err(AppError::Offline)
            } else {
                self.api.download_image(kind.size(), remote)
            }
        });
        match result {
            Ok(path) => path
                .into_os_string()
                .into_string()
                .map_or(Image::Absent, Image::Cached),
            Err(error) => {
                log::warn!("could not cache an image: {error}");
                self.offline |= matches!(error, AppError::Offline);
                match error {
                    AppError::Offline | AppError::Io(_) | AppError::Tmdb(429 | 500..=599) => {
                        Image::Unavailable
                    }
                    _ => Image::Absent,
                }
            }
        }
    }
}

impl Image {
    fn path(self) -> Option<String> {
        match self {
            Self::Cached(path) => Some(path),
            Self::Absent | Self::Unavailable => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tmdb::refresh::testing::{FakeApi, TempDir};

    #[test]
    fn the_year_is_dropped_when_nothing_matches() {
        let api = FakeApi::default()
            .json(
                "/search/tv?query=Dark&first_air_date_year=1999",
                json!({"results": []}),
            )
            .json(
                "/search/tv?query=Dark",
                json!({"results": [{"id": 7, "name": "Dark", "first_air_date": "2000-01-01"}]}),
            );
        let found = find_match(&api, TitleKind::Show, "Dark", Some(1999)).unwrap();
        assert_eq!(found.map(|m| (m.tmdb_id, m.doubt)), Some((7, None)));
    }

    #[test]
    fn a_year_can_be_part_of_the_title() {
        let api = FakeApi::default()
            .json(
                "/search/movie?query=Wonder&year=1984",
                json!({"results": []}),
            )
            .json(
                "/search/movie?query=Wonder",
                json!({"results": [{"id": 1, "title": "Wonder", "release_date": "2017-01-01"}]}),
            )
            .json(
                "/search/movie?query=Wonder 1984",
                json!({"results": [{"id": 2, "title": "Wonder 1984", "release_date": "2020-01-01"}]}),
            );
        let found = find_match(&api, TitleKind::Movie, "Wonder", Some(1984)).unwrap();
        assert_eq!(found.map(|m| (m.tmdb_id, m.doubt)), Some((2, None)));
    }

    #[test]
    fn a_shorter_name_is_only_a_guess() {
        let api = FakeApi::default()
            .json("/search/tv?query=Ben 10 Classic", json!({"results": []}))
            .json(
                "/search/tv?query=Ben 10",
                json!({"results": [
                    {"id": 2, "name": "Ben 10", "first_air_date": "2016-01-01", "vote_count": 90},
                    {"id": 1, "name": "Ben 10", "first_air_date": "2005-01-01", "vote_count": 10},
                    {"id": 3, "name": "Ben 10 Extra", "first_air_date": "2001-01-01"},
                ]}),
            )
            .json("/search/tv?query=Beach Trip", json!({"results": []}));
        let find = |title| find_match(&api, TitleKind::Show, title, None).unwrap();
        let guess = find("Ben 10 Classic").unwrap();
        assert_eq!((guess.tmdb_id, guess.doubt), (1, Some(Doubt::Name)));
        assert_eq!(find("Beach Trip"), None);
    }

    #[test]
    fn the_country_chooses_between_remakes() {
        let api = FakeApi::default().json(
            "/search/tv?query=The Office",
            json!({"results": [
                {"id": 1, "name": "The Office", "vote_count": 9, "origin_country": ["US"]},
                {"id": 2, "name": "The Office", "vote_count": 5, "origin_country": ["GB"]},
            ]}),
        );
        let find = |title| {
            find_match(&api, TitleKind::Show, title, None)
                .unwrap()
                .unwrap()
        };
        assert_eq!(find("The Office (US)").tmdb_id, 1);
        assert_eq!(find("The Office (UK)").tmdb_id, 2);
        assert_eq!(find("The Office UK").doubt, None);
    }

    fn on_disk(season: u32, episode: u32, name: &str) -> LocalEpisode {
        LocalEpisode {
            season,
            episode,
            name: Some(name.to_string()).filter(|n| !n.is_empty()),
        }
    }

    #[test]
    fn the_name_of_an_episode_beats_its_number() {
        let api = FakeApi::default()
            .json(
                "/tv/7?append_to_response=credits",
                json!({"name": "Dark", "seasons": [{"season_number": 1}, {"season_number": 2}]}),
            )
            .json(
                "/tv/7/season/1",
                json!({"episodes": [
                    {"episode_number": 1, "name": "The Door"},
                    {"episode_number": 2, "name": "A Key"},
                    {"episode_number": 3, "name": "Third"},
                ]}),
            )
            .json(
                "/tv/7/season/2",
                json!({"episodes": [{"episode_number": 5, "name": "Far Away"}]}),
            );
        let dir = TempDir::new("fetch-order");
        let images = ImageCache::new(dir.path());
        let local = [
            on_disk(1, 1, "A Key"),
            on_disk(1, 2, "far away"),
            on_disk(1, 3, "Something else"),
        ];
        let fetched = fetch(&api, &images, TitleKind::Show, 7, &local).unwrap();
        let names: Vec<_> = fetched
            .episodes
            .iter()
            .map(|e| (e.episode, e.name.as_deref().unwrap()))
            .collect();
        assert_eq!(names, [(1, "A Key"), (2, "Far Away"), (3, "Third")]);
    }

    #[test]
    fn only_local_seasons_and_episodes_are_fetched() {
        let api = FakeApi::default()
            .json("/tv/7?append_to_response=credits", json!({"name": "Dark"}))
            .json(
                "/tv/7/season/1",
                json!({"episodes": [
                    {"episode_number": 1, "name": "One", "still_path": "/s1.jpg"},
                    {"episode_number": 2, "name": "Two"},
                ]}),
            )
            .fail("/tv/7/season/9", 404);
        let dir = TempDir::new("fetch-show");
        let images = ImageCache::new(dir.path());
        let fetched = fetch(
            &api,
            &images,
            TitleKind::Show,
            7,
            &[on_disk(1, 1, ""), on_disk(9, 1, "")],
        )
        .unwrap();
        assert_eq!(fetched.episodes.len(), 1);
        assert!(fetched.episodes[0].still_path.is_some());
        assert!(fetched.is_complete());
    }

    #[test]
    fn a_failing_season_fails_the_fetch() {
        let api = FakeApi::default()
            .json("/tv/7?append_to_response=credits", json!({"name": "Dark"}))
            .fail("/tv/7/season/1", 500);
        let dir = TempDir::new("fetch-fail");
        let images = ImageCache::new(dir.path());
        let result = fetch(&api, &images, TitleKind::Show, 7, &[on_disk(1, 1, "")]);
        assert!(matches!(result, Err(AppError::Tmdb(500))));
    }

    #[test]
    fn going_offline_stops_further_image_downloads() {
        let api = FakeApi::default()
            .json(
                "/movie/5?append_to_response=credits,release_dates",
                json!({"title": "Heat", "poster_path": "/p.jpg", "backdrop_path": "/b.jpg"}),
            )
            .images_offline();
        let dir = TempDir::new("fetch-offline");
        let images = ImageCache::new(dir.path());
        let fetched = fetch(&api, &images, TitleKind::Movie, 5, &[]).unwrap();
        assert_eq!(fetched.poster, Image::Unavailable);
        assert_eq!(fetched.backdrop, Image::Unavailable);
        assert!(!fetched.is_complete());
        assert_eq!(api.downloads(), 1);
    }
}
