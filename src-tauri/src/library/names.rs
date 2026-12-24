//! Turns raw file and folder names into clean titles. Pure, no I/O.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// All patterns are constants, so a failure here is a programming error that
/// every parser test would catch.
pub fn pattern(source: &str) -> Regex {
    #[allow(clippy::expect_used)]
    Regex::new(source).expect("invalid built-in pattern")
}

/// Later numbers are part of the title, as in `Blade Runner 2049`.
static YEAR: LazyLock<Regex> = LazyLock::new(|| pattern(r"19\d{2}|20[0-3]\d"));
static DATE_REST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[ ._-](?:0\d|1[0-2])[ ._-][0-3]\d(?:$|[^0-9])"));
/// Where the title ends and the details of the release begin.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:^|[ ._\-\[\(\{])(480p|576p|720p|1080[pi]|2160p|4k|uhd|hdr10\+?|hdr|dv|x26[45]|h[ ._]?26[45]|hevc|av1|xvid|divx|(?:8|10)[ ._-]?bit|blu-?ray|brrip|bdrip|web-?dl|web-?rip|hd-?rip|hdtv|hd-?cam|cam-?rip|hd-?ts|dvd-?rip|dvd-?scr|amzn|dsnp|aac(?:[ ._]?[257][ ._]?[01])?|e?ac-?3|dts(?:-?hd)?|ddp?\+?(?:[ ._]?[257][ ._]?[01])?|atmos|remux|proper|repack|(?:dual|multi)[ ._-]?audio|[em]subs?)(?:$|[ ._\-\]\)\}\[\(\{])",
    )
});
/// `Extended Cut`, `UNRATED` and the like at the end of a title.
static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:[ ._-]+(?:unrated|uncut|remastered|(?:extended|theatrical|imax|special|ultimate|collector'?s|director'?s|final)(?:[ ._]+(?:cut|edition|version))|extended|imax))+[ ._-]*$",
    )
});
/// `@Uploader` at the start or the end of a name.
static UPLOADER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\s._-]*@[a-zA-Z0-9]+[\s._-]+"));
static UPLOADER_END: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\s._-]+@\w+$"));
static WEBSITE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^[\s._\[(-]*(?:www\.[a-z0-9-]+\.[a-z]{2,6}[\])]?[\s._-]+|[a-z0-9-]+\.(?:com|net|org|info|to|tv|me|in|cc|xyz)[\])]?\s+-\s+)",
    )
});
static COPY: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\s+-\s+copy(?:\s*\(\d+\))?$"));
static SQUARE_GROUP: LazyLock<Regex> = LazyLock::new(|| pattern(r"\[([^\]]*)\]|\{([^}]*)\}"));
static PAREN_GROUP: LazyLock<Regex> = LazyLock::new(|| pattern(r"\(([^)]*)\)"));
/// Tells two shows with the same name apart.
static COUNTRY: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:US|UK|AU|NZ|CA|IN)$"));

/// Uploaders like to write names in special letters such as `𝐓`.
pub fn plain_letters(raw: &str) -> String {
    let plain = |c: char| {
        let code = u32::from(c);
        let ascii = match code {
            // Alphabets of A to Z and a to z, one style after the other.
            0x1D400..=0x1D6A3 => match (code - 0x1D400) % 52 {
                upper @ 0..=25 => u32::from('A') + upper,
                lower => u32::from('a') + lower - 26,
            },
            0x1D7CE..=0x1D7FF => u32::from('0') + (code - 0x1D7CE) % 10,
            0xFF01..=0xFF5E => code - 0xFEE0,
            _ => return c,
        };
        char::from_u32(ascii).unwrap_or(c)
    };
    raw.chars().map(plain).collect()
}

/// Drops what is in front of or behind the name itself.
pub fn strip_wrapping(raw: &str) -> &str {
    let mut text = raw;
    for junk in [&*WEBSITE, &*UPLOADER] {
        if let Some(found) = junk.find(text) {
            let rest = &text[found.end()..];
            if !clean(rest).is_empty() {
                text = rest;
            }
        }
    }
    for junk in [&*COPY, &*UPLOADER_END] {
        if let Some(found) = junk.find(text) {
            if !clean(&text[..found.start()]).is_empty() {
                text = &text[..found.start()];
            }
        }
    }
    text
}

/// Splits a raw name into a clean title and the release year, if there is one.
pub fn split_title(raw: &str) -> (String, Option<u16>) {
    let text = strip_groups(raw);
    let text = strip_wrapping(&text);
    let head = before_tags(text);

    // The last year that still leaves a title in front of it, so that
    // "2001 A Space Odyssey 1968" and "1917 2019" work.
    let year = YEAR
        .find_iter(head)
        .filter(|m| {
            let alone = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
            alone(head[..m.start()].chars().next_back()) && alone(head[m.end()..].chars().next())
        })
        // A whole date is needed to tell recordings apart.
        .filter(|m| !DATE_REST.is_match(&head[m.end()..]))
        .filter(|m| !clean(&head[..m.start()]).is_empty())
        .last();

    match year {
        Some(m) => (clean_title(&head[..m.start()]), m.as_str().parse().ok()),
        None => (clean_title(head), None),
    }
}

/// The part in front of the details of the release.
pub fn before_tags(text: &str) -> &str {
    let start = TAG
        .captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.start()))
        .find(|&start| !clean(&text[..start]).is_empty());
    &text[..start.unwrap_or(text.len())]
}

/// Empty if the details of the release come first.
pub fn before_first_tag(text: &str) -> &str {
    let start = TAG.captures(text).and_then(|c| c.get(1).map(|m| m.start()));
    &text[..start.unwrap_or(text.len())]
}

/// True for a folder such as `1080p WEB-DL`, which names no title.
pub fn is_only_tags(name: &str) -> bool {
    let mut rest = name.to_string();
    let mut found = false;
    while let Some(range) = TAG
        .captures(&rest)
        .and_then(|c| c.get(1).map(|m| m.range()))
    {
        rest.replace_range(range, " ");
        found = true;
    }
    found && clean(&rest).is_empty()
}

pub fn has_tag(name: &str) -> bool {
    TAG.is_match(name)
}

/// The same letters and digits, whatever is between them.
pub fn same_name(a: &str, b: &str) -> bool {
    let letters = |name: &str| -> String {
        name.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let a = letters(a);
    !a.is_empty() && a == letters(b)
}

/// Drops `[..]`, `{..}` and `(..)` junk, keeping the content when it is a year.
fn strip_groups(raw: &str) -> String {
    let is_year = |s: &str| {
        let s = s.trim();
        s.len() == 4 && YEAR.is_match(s)
    };
    let without_square = SQUARE_GROUP.replace_all(raw, |c: &Captures<'_>| {
        let inner = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
        if is_year(inner) {
            format!(" {} ", inner.trim())
        } else {
            " ".to_string()
        }
    });
    PAREN_GROUP
        .replace_all(&without_square, |c: &Captures<'_>| {
            let whole = c.get(0);
            if is_year(&c[1]) || COUNTRY.is_match(c[1].trim()) {
                format!(" {} ", c[1].trim())
            } else if whole.is_some_and(|m| m.start() == 0) {
                // "(500) Days of Summer": a leading group is part of the title.
                c[0].to_string()
            } else {
                " ".to_string()
            }
        })
        .into_owned()
}

fn clean_title(raw: &str) -> String {
    if let Some(edition) = EDITION.find(raw) {
        let title = clean(&raw[..edition.start()]);
        let whole = !["", "the", "a", "an"].contains(&title.to_lowercase().as_str());
        if whole {
            return title;
        }
    }
    clean(raw)
}

pub fn clean(raw: &str) -> String {
    let spaced = raw.replace(['.', '_'], " ");
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined
        .trim_matches(|c: char| c.is_whitespace() || "-–—:,[{".contains(c))
        // An opening parenthesis can be left over when we cut at a tag.
        .trim_end_matches([' ', '(', '-']);
    fix_case(trimmed)
}

/// Title-cases names that are entirely lowercase or entirely uppercase.
fn fix_case(name: &str) -> String {
    let has_lower = name.chars().any(char::is_lowercase);
    let has_upper = name.chars().any(char::is_uppercase);
    if has_lower == has_upper {
        return name.to_string();
    }
    let mut result = String::with_capacity(name.len());
    for word in name.split_inclusive([' ', '-']) {
        // "M3GAN" is not a shouted word.
        if has_upper && word.chars().any(|c| c.is_ascii_digit()) {
            result.push_str(word);
            continue;
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            result.extend(first.to_uppercase());
            result.extend(chars.flat_map(char::to_lowercase));
        }
    }
    result
}
