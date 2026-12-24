//! Choosing a search result and trimming TMDB's JSON. Pure, no I/O.
//!
//! Image paths returned here are TMDB's remote ones, such as `/abc.jpg`.

use serde_json::Value;

use super::metadata::{CastMember, Metadata, SeasonInfo};
use crate::library::group::{normalize, TitleKind};

const MAX_CAST: usize = 15;
const PREFERRED_COUNTRY: &str = "US";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub tmdb_id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub poster: Option<String>,
    /// How many people rated it, which tells the known one from its namesakes.
    pub votes: u64,
    /// Hardly anyone rated it, so it is rarely the one that is meant.
    pub obscure: bool,
    /// Codes such as `US`. Only shows have them in search results.
    pub countries: Vec<String>,
}

/// Why a match may be wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    /// The year in the file name is another one.
    Year,
    /// The titles are not the same.
    Name,
    /// Several entries have this title.
    Several,
    /// Hardly anyone knows it.
    Obscure,
    /// There are seasons on disk that TMDB does not have.
    Seasons,
}

impl Doubt {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Year => "year",
            Self::Name => "name",
            Self::Several => "several",
            Self::Obscure => "obscure",
            Self::Seasons => "seasons",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub tmdb_id: i64,
    pub doubt: Option<Doubt>,
}

/// A trimmed details response. `metadata` has no profile paths yet.
#[derive(Debug, Default, PartialEq)]
pub struct Details {
    pub metadata: Metadata,
    /// The year of the newest episode of a show.
    pub last_year: Option<i64>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    /// One entry for each member of `metadata.cast`, in the same order.
    pub profiles: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEpisode {
    pub number: u32,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub still: Option<String>,
}

/// TMDB names a few fields differently for movies and shows.
fn title_fields(kind: TitleKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        TitleKind::Movie => ("title", "original_title", "release_date"),
        TitleKind::Show => ("name", "original_name", "first_air_date"),
    }
}

/// A string field, treating an empty one as absent.
fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn number(value: &Value, key: &str) -> Option<u32> {
    value[key].as_u64().and_then(|n| u32::try_from(n).ok())
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// The year of a `YYYY-MM-DD` date.
fn year_of(value: &Value, key: &str) -> Option<i64> {
    value[key].as_str()?.get(..4)?.parse().ok()
}

pub fn search_results(kind: TitleKind, response: &Value) -> Vec<SearchResult> {
    let (title, original, date) = title_fields(kind);
    list(response, "results")
        .iter()
        .filter_map(|result| {
            Some(SearchResult {
                tmdb_id: result["id"].as_i64()?,
                title: text(result, title)?,
                original_title: text(result, original),
                year: year_of(result, date),
                poster: text(result, "poster_path"),
                votes: result["vote_count"].as_u64().unwrap_or(0),
                obscure: result["vote_count"].as_u64().is_some_and(|v| v < FEW_VOTES),
                countries: list(result, "origin_country")
                    .iter()
                    .filter_map(|code| code.as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect()
}

/// Release dates differ a little between countries.
const SAME_YEAR: i64 = 1;
/// A title this much better known than its namesakes is the one that is meant.
const CLEARLY_KNOWN: u64 = 10;
/// With fewer votes than this, an entry is one that hardly anyone has seen.
const FEW_VOTES: u64 = 3;

/// The same title can be written in many ways: `Rocky II` or `Rocky 2`,
/// `Shōgun` or `Shogun`, `Spider-Man` or `Spiderman`. This leaves none of that,
/// nor the article, which file names often drop.
#[derive(Debug, PartialEq, Eq)]
struct Name {
    whole: String,
    short: String,
}

impl Name {
    fn new(title: &str) -> Self {
        let plain: String = title.to_lowercase().chars().map(without_accent).collect();
        let words = normalize(&plain);
        let words: Vec<&str> = words.split(' ').map(as_digit).collect();
        let short = match words.as_slice() {
            ["the" | "a" | "an", rest @ ..] if !rest.is_empty() => rest.concat(),
            all => all.concat(),
        };
        Self {
            whole: words.concat(),
            short,
        }
    }
}

fn as_digit(word: &str) -> &str {
    match word {
        "ii" | "two" => "2",
        "iii" | "three" => "3",
        "iv" | "four" => "4",
        "v" | "five" => "5",
        "vi" | "six" => "6",
        "vii" | "seven" => "7",
        "viii" | "eight" => "8",
        "ix" | "nine" => "9",
        "x" | "ten" => "10",
        "one" => "1",
        other => other,
    }
}

fn without_accent(letter: char) -> char {
    match letter {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' | 'ģ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ł' | 'ľ' | 'ļ' => 'l',
        'ñ' | 'ń' | 'ň' | 'ņ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' | 'ș' => 's',
        'ť' | 'ţ' | 'ț' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// `The Office (US)` is called `The Office` on TMDB. Splits off the country.
pub fn split_country(title: &str) -> Option<(&str, &'static str)> {
    let end = title.trim_end_matches(')');
    let start = end.rfind([' ', '('])?;
    let code = match &end[start + 1..] {
        "US" | "USA" => "US",
        "UK" | "GB" => "GB",
        "AU" => "AU",
        "NZ" => "NZ",
        "CA" => "CA",
        _ => return None,
    };
    let rest = title[..start].trim_end_matches([' ', '(']);
    (!rest.is_empty()).then_some((rest, code))
}

/// Chooses the result that fits the title and year best, and says how sure
/// that is. TMDB lists the most relevant ones first.
pub fn pick_best(results: &[SearchResult], wanted: &str, year: Option<i64>) -> Option<Match> {
    let wanted = Name::new(wanted);
    // Titles with no letters or digits are all alike.
    let named = |r: &SearchResult, fits: &dyn Fn(&Name) -> bool| {
        std::iter::once(&r.title)
            .chain(&r.original_title)
            .map(|title| Name::new(title))
            .any(|name| !name.whole.is_empty() && !wanted.whole.is_empty() && fits(&name))
    };
    let exact = |r: &&SearchResult| named(r, &|name| name.whole == wanted.whole);
    let close = |r: &&SearchResult| named(r, &|name| name.short == wanted.short);
    let partly = |r: &&SearchResult| {
        named(r, &|name| {
            name.short.contains(&wanted.short) || wanted.short.contains(&name.short)
        })
    };
    let found = |r: &SearchResult, doubt| {
        Some(Match {
            tmdb_id: r.tmdb_id,
            doubt,
        })
    };

    let Some(year) = year else {
        let same: Vec<_> = match results.iter().filter(exact).collect::<Vec<_>>() {
            same if same.is_empty() => results.iter().filter(close).collect(),
            same => same,
        };
        let Some(best) = same.iter().max_by_key(|r| r.votes) else {
            return results.first().and_then(|r| found(r, Some(Doubt::Name)));
        };
        let others = same.iter().filter(|r| r.tmdb_id != best.tmdb_id);
        let clear = others
            .map(|r| r.votes)
            .max()
            .is_none_or(|votes| best.votes >= (votes + 1) * CLEARLY_KNOWN);
        if clear {
            return found(best, best.obscure.then_some(Doubt::Obscure));
        }
        return found(same[0], Some(Doubt::Several));
    };

    let apart = |r: &SearchResult| r.year.map_or(i64::MAX, |y| (y - year).abs());
    let in_time: Vec<_> = {
        let mut in_time: Vec<_> = results.iter().filter(|r| apart(r) <= SAME_YEAR).collect();
        in_time.sort_by_key(|r| apart(r));
        in_time
    };
    let of = |fits: &dyn Fn(&&SearchResult) -> bool| in_time.iter().copied().find(fits);
    if let Some(r) = of(&exact).or_else(|| of(&close)) {
        // A year that is only nearly right may belong to a namesake, while the
        // famous one has its own year: `Avatar 2005` is hardly the one of 2006.
        let famous = results
            .iter()
            .filter(|other| Name::new(&other.title).short == wanted.short)
            .filter(|other| apart(other) > SAME_YEAR)
            .filter(|other| other.votes >= (r.votes + 1) * CLEARLY_KNOWN)
            .max_by_key(|other| other.votes);
        return match famous.filter(|_| apart(r) > 0) {
            Some(famous) => found(famous, Some(Doubt::Year)),
            None => found(r, r.obscure.then_some(Doubt::Obscure)),
        };
    }
    if let Some(r) = of(&partly) {
        return found(r, Some(Doubt::Name));
    }
    if let Some(r) = results
        .iter()
        .find(exact)
        .or_else(|| results.iter().find(close))
    {
        return found(r, Some(Doubt::Year));
    }
    let first = in_time.first().copied().or_else(|| results.first())?;
    found(first, Some(Doubt::Name))
}

/// True if the match is from exactly this year.
pub fn is_from(results: &[SearchResult], found: Match, year: i64) -> bool {
    results
        .iter()
        .any(|r| r.tmdb_id == found.tmdb_id && r.year == Some(year))
}

/// The result for a title without its last words, `left_out`.
pub fn pick_shorter(
    results: &[SearchResult],
    shorter: &str,
    left_out: &[&str],
    year: Option<i64>,
) -> Option<Match> {
    let wanted = Name::new(shorter);
    let mut same = results
        .iter()
        .filter(|r| Name::new(&r.title).short == wanted.short)
        .filter(|r| match (year, r.year) {
            (Some(a), Some(b)) => (a - b).abs() <= SAME_YEAR,
            (Some(_), None) => false,
            (None, _) => true,
        });
    let first_one = left_out
        .iter()
        .any(|word| ["classic", "original"].contains(&word.to_lowercase().as_str()));
    let best = if first_one {
        same.min_by_key(|r| r.year.unwrap_or(i64::MAX))
    } else {
        same.next()
    }?;
    Some(Match {
        tmdb_id: best.tmdb_id,
        doubt: Some(Doubt::Name),
    })
}

/// Fails (`None`) if the response is not a details object with a title.
pub fn details(kind: TitleKind, response: &Value) -> Option<Details> {
    let (title, _, date) = title_fields(kind);
    let credits = &response["credits"];
    let (cast, profiles) = list(credits, "cast")
        .iter()
        .filter_map(|member| {
            let cast = CastMember {
                name: text(member, "name")?,
                character: text(member, "character"),
                profile_path: None,
            };
            Some((cast, text(member, "profile_path")))
        })
        .take(MAX_CAST)
        .unzip();

    let metadata = Metadata {
        title: text(response, title)?,
        year: year_of(response, date),
        overview: text(response, "overview"),
        tagline: text(response, "tagline"),
        genres: list(response, "genres")
            .iter()
            .filter_map(|genre| text(genre, "name"))
            .collect(),
        runtime: match kind {
            TitleKind::Movie => number(response, "runtime"),
            TitleKind::Show => list(response, "episode_run_time")
                .first()
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
        }
        .filter(|minutes| *minutes > 0),
        // TMDB reports 0 for titles nobody has rated.
        rating: response["vote_average"].as_f64().filter(|r| *r > 0.0),
        certification: certification(response),
        cast,
        directors: match kind {
            TitleKind::Movie => directors(credits),
            TitleKind::Show => list(response, "created_by")
                .iter()
                .filter_map(|creator| text(creator, "name"))
                .collect(),
        },
        seasons: list(response, "seasons")
            .iter()
            .filter_map(|season| {
                Some(SeasonInfo {
                    number: number(season, "season_number")?,
                    name: text(season, "name"),
                    episode_count: number(season, "episode_count"),
                })
            })
            .collect(),
    };

    Some(Details {
        metadata,
        last_year: year_of(response, "last_air_date"),
        poster: text(response, "poster_path"),
        backdrop: text(response, "backdrop_path"),
        profiles,
    })
}

fn directors(credits: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for member in list(credits, "crew") {
        if member["job"] == "Director" {
            if let Some(name) = text(member, "name").filter(|name| !names.contains(name)) {
                names.push(name);
            }
        }
    }
    names
}

/// From a movie's `release_dates`: the US certification if there is one,
/// otherwise the first country that has any.
fn certification(response: &Value) -> Option<String> {
    let countries = list(&response["release_dates"], "results");
    let of = |country: &Value| {
        list(country, "release_dates")
            .iter()
            .find_map(|release| text(release, "certification"))
    };
    countries
        .iter()
        .filter(|country| country["iso_3166_1"] == PREFERRED_COUNTRY)
        .find_map(of)
        .or_else(|| countries.iter().find_map(of))
}

/// The episodes of a season response.
pub fn episodes(response: &Value) -> Vec<RemoteEpisode> {
    list(response, "episodes")
        .iter()
        .filter_map(|episode| {
            Some(RemoteEpisode {
                number: number(episode, "episode_number")?,
                name: text(episode, "name"),
                overview: text(episode, "overview"),
                still: text(episode, "still_path"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_exact_title_beats_the_first_result() {
        let response = json!({"results": [
            {"id": 1, "title": "Heat Wave", "release_date": "1990-05-01"},
            {"id": 2, "title": "HEAT!", "release_date": "1995-12-15", "poster_path": "/h.jpg"},
            {"id": 3, "title": "Chaleur", "original_title": "The Heat", "release_date": ""},
        ]});
        let results = search_results(TitleKind::Movie, &response);
        assert_eq!(results.len(), 3);

        assert_eq!((results[1].tmdb_id, results[1].year), (2, Some(1995)));
        assert_eq!(results[1].poster.as_deref(), Some("/h.jpg"));
        assert_eq!(results[2].year, None);
        let pick = |wanted| pick_best(&results, wanted, None).unwrap();
        assert_eq!(pick("heat"), sure(2));
        assert_eq!(pick("the heat"), sure(3));
        assert_eq!(pick("something else"), unsure(1, Doubt::Name));
        assert_eq!(pick_best(&[], "heat", None), None);
    }

    fn sure(tmdb_id: i64) -> Match {
        Match {
            tmdb_id,
            doubt: None,
        }
    }

    fn unsure(tmdb_id: i64, doubt: Doubt) -> Match {
        Match {
            tmdb_id,
            doubt: Some(doubt),
        }
    }

    fn result(tmdb_id: i64, title: &str, year: i64, votes: u64) -> SearchResult {
        SearchResult {
            tmdb_id,
            title: title.into(),
            original_title: None,
            year: Some(year),
            poster: None,
            votes,
            obscure: votes < FEW_VOTES,
            countries: Vec::new(),
        }
    }

    #[test]
    fn a_namesake_with_nearly_the_right_year_does_not_win_over_a_famous_title() {
        let mut dark = result(2, "Dark Nemesis", 2011, 40);
        dark.original_title = Some("The Dark Knight".into());
        let known = result(1, "The Dark Knight", 2008, 30_000);
        let of = |results: &[SearchResult], title, year| pick_best(results, title, Some(year));
        let doubtful = |id, doubt| Some(Match { tmdb_id: id, doubt });
        let both = [dark.clone(), known.clone()];
        assert_eq!(
            of(&both, "The Dark Knight", 2012),
            doubtful(1, Some(Doubt::Year))
        );
        // Its very own year still finds it, and so does one with no rival.
        assert_eq!(of(&both, "The Dark Knight", 2011), doubtful(2, None));
        assert_eq!(of(&[dark], "The Dark Knight", 2012), doubtful(2, None));
        // The famous one itself may be a year off.
        assert_eq!(of(&[known], "The Dark Knight", 2009), doubtful(1, None));
    }

    #[test]
    fn a_title_hardly_anyone_knows_is_in_doubt() {
        let results = [result(1, "Interstelar", 2014, 0)];
        for year in [Some(2014), None] {
            let found = pick_best(&results, "Interstelar", year).unwrap();
            assert_eq!(found.doubt, Some(Doubt::Obscure));
        }
        // An answer that says nothing about votes is no reason to ask.
        let response = json!({"results": [{"id": 1, "title": "Heat"}]});
        assert!(!search_results(TitleKind::Movie, &response)[0].obscure);
    }

    #[test]
    fn the_same_name_can_be_written_differently() {
        for (file, tmdb) in [
            ("Rocky 2", "Rocky II"),
            ("Shogun", "Shōgun"),
            ("Spiderman", "Spider-Man"),
            ("WALL E", "WALL·E"),
            ("Dune Part 1", "Dune: Part One"),
            ("Office", "The Office"),
            ("Law and Order", "Law & Order"),
        ] {
            let results = [result(1, tmdb, 2000, 5)];
            assert_eq!(
                pick_best(&results, file, Some(2000)),
                Some(sure(1)),
                "{file}"
            );
        }
        for (file, tmdb) in [("Rocky", "Rocky II"), ("Alien", "Aliens"), ("The", "A")] {
            let results = [result(1, tmdb, 2000, 5)];
            let found = pick_best(&results, file, Some(2000)).unwrap();
            assert_eq!(found.doubt, Some(Doubt::Name), "{file}");
        }
    }

    #[test]
    fn countries_are_not_part_of_the_name() {
        assert_eq!(split_country("The Office (US)"), Some(("The Office", "US")));
        assert_eq!(split_country("The Office UK"), Some(("The Office", "GB")));
        assert_eq!(split_country("US"), None);
        assert_eq!(split_country("Let us"), None);
    }

    #[test]
    fn the_year_has_to_agree() {
        // TMDB's own year filter also finds old movies that were shown again.
        let results = [
            result(1, "Hunter", 1987, 9000),
            result(2, "The Hunter", 2018, 500),
            result(3, "Hunter Rising", 2018, 10),
        ];
        let pick = |wanted, year| pick_best(&results, wanted, Some(year)).unwrap();
        assert_eq!(pick("Hunter", 2018), sure(2));
        assert_eq!(pick("Hunter", 1988), sure(1));
        assert_eq!(pick("Hunter", 2005), unsure(1, Doubt::Year));
        assert_eq!(pick("Rising", 2018), unsure(3, Doubt::Name));
    }

    #[test]
    fn a_well_known_title_beats_its_namesakes() {
        let known = [result(1, "Dark", 2005, 3), result(2, "Dark", 2017, 6000)];
        assert_eq!(pick_best(&known, "Dark", None), Some(sure(2)));
        let alike = [result(1, "Dark", 2005, 30), result(2, "Dark", 2017, 60)];
        assert_eq!(
            pick_best(&alike, "Dark", None),
            Some(unsure(1, Doubt::Several))
        );
    }

    #[test]
    fn shows_use_their_own_field_names() {
        let response = json!({"results": [
            {"id": 7, "name": "Dark", "first_air_date": "2017-12-01"},
            {"name": "No id"},
        ]});
        let results = search_results(TitleKind::Show, &response);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].year, Some(2017));
    }

    #[test]
    fn trims_a_movie() {
        let cast: Vec<_> = (0..20)
            .map(|i| json!({"name": format!("Actor {i}"), "character": "", "profile_path": null}))
            .collect();
        let response = json!({
            "title": "Heat", "release_date": "1995-12-15", "overview": "A heist.",
            "tagline": "", "runtime": 170, "vote_average": 7.9,
            "genres": [{"id": 80, "name": "Crime"}],
            "poster_path": "/p.jpg", "backdrop_path": null,
            "credits": {"cast": cast, "crew": [
                {"job": "Director", "name": "Michael Mann"},
                {"job": "Producer", "name": "Someone"},
            ]},
            "release_dates": {"results": [
                {"iso_3166_1": "DE", "release_dates": [{"certification": "16"}]},
                {"iso_3166_1": "US", "release_dates": [
                    {"certification": ""}, {"certification": "R"}]},
            ]},
        });
        let details = details(TitleKind::Movie, &response).unwrap();
        let meta = &details.metadata;
        assert_eq!(meta.title, "Heat");
        assert_eq!(meta.year, Some(1995));
        assert_eq!(meta.runtime, Some(170));
        assert_eq!(meta.tagline, None);
        assert_eq!(meta.genres, ["Crime"]);
        assert_eq!(meta.directors, ["Michael Mann"]);
        assert_eq!(meta.certification.as_deref(), Some("R"));
        assert_eq!(meta.cast.len(), 15);
        assert_eq!(meta.cast[0].character, None);
        assert_eq!(details.profiles.len(), 15);
        assert_eq!(details.poster.as_deref(), Some("/p.jpg"));
        assert_eq!(details.backdrop, None);
    }

    #[test]
    fn another_country_is_used_without_a_us_certification() {
        let response = json!({"release_dates": {"results": [
            {"iso_3166_1": "FR", "release_dates": [{"certification": ""}]},
            {"iso_3166_1": "DE", "release_dates": [{"certification": "16"}]},
        ]}});
        assert_eq!(certification(&response).as_deref(), Some("16"));
        assert_eq!(certification(&json!({})), None);
    }

    #[test]
    fn trims_a_show() {
        let response = json!({
            "name": "Dark", "first_air_date": "2017-12-01", "episode_run_time": [],
            "vote_average": 0, "created_by": [{"name": "Baran bo Odar"}],
            "seasons": [{"season_number": 1, "name": "Season 1", "episode_count": 10}],
            "credits": {"cast": [{"name": "Louis", "character": "Jonas", "profile_path": "/l.jpg"}]},
        });
        let details = details(TitleKind::Show, &response).unwrap();
        assert_eq!(details.metadata.directors, ["Baran bo Odar"]);
        assert_eq!(details.metadata.runtime, None);
        assert_eq!(details.metadata.rating, None);
        assert_eq!(details.metadata.seasons[0].episode_count, Some(10));
        assert_eq!(details.profiles, [Some("/l.jpg".to_string())]);
        assert!(super::details(TitleKind::Show, &json!({"success": false})).is_none());
    }

    #[test]
    fn reads_season_episodes() {
        let response = json!({"episodes": [
            {"episode_number": 1, "name": "Secrets", "overview": "", "still_path": "/s.jpg"},
            {"name": "no number"},
        ]});
        let episodes = episodes(&response);
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].name.as_deref(), Some("Secrets"));
        assert_eq!(episodes[0].overview, None);
        assert_eq!(episodes[0].still.as_deref(), Some("/s.jpg"));
    }
}
