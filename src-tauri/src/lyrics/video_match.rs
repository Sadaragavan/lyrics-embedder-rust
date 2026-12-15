//! Chooses the YouTube Music song that is the same recording as a local file, so that Limusic,
//! which looks lyrics up by video ID, can be used without asking about every track.
//!
//! Wrong lyrics are worse than none, so hits are rejected before they are ranked:
//!
//! 1. Drop a hit whose title, artist, version, numbering or length says it is another recording.
//! 2. Score the rest on title, artist, length, album and search position, and take the best.
//! 3. Call that pick sure only when title, artist and length all agree closely.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use strsim::normalized_damerau_levenshtein;
use unicode_normalization::UnicodeNormalization;

use super::matching::{clean_search_title, detect_part_number_mismatch};

const TITLE_FLOOR: f64 = 0.75;
const TITLE_SURE: f64 = 0.92;
const ARTIST_FLOOR: f64 = 0.7;
const ARTIST_SURE: f64 = 0.85;
/// Synced lyrics drift audibly beyond this, so a sure pick must be at least this close.
const SURE_LENGTH_SEC: f64 = 2.0;

/// Words that mark a different performance or edit. "Remaster" is left out on purpose: it is
/// the same performance, and the length check catches a changed edit.
const VERSION_WORDS: &[(&str, &str)] = &[
    ("live", "live"),
    ("unplugged", "unplugged"),
    ("acoustic", "acoustic"),
    ("remix", "remix"),
    ("mashup", "mashup"),
    ("instrumental", "instrumental"),
    ("karaoke", "karaoke"),
    ("a cappella", "a cappella"),
    ("acapella", "a cappella"),
    ("cover", "cover"),
    ("demo", "demo"),
    ("reprise", "reprise"),
    ("sped up", "sped up"),
    ("slowed", "slowed"),
    ("reverb", "reverb"),
    ("nightcore", "nightcore"),
    ("lofi", "lofi"),
    ("lo fi", "lofi"),
    ("8d", "8d"),
    ("radio edit", "radio edit"),
    ("extended", "extended"),
    ("tv size", "tv size"),
    ("female", "female"),
    ("male", "male"),
    ("duet", "duet"),
    ("sad version", "sad version"),
];

/// "(From "Some Film")" says where a song is from, not which recording it is.
static FROM_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\(\[]\s*from\b[^\)\]]*[\)\]]|\s+-\s+from\b.*$").unwrap()
});
/// A " - ..." ending that describes the release rather than naming the song.
static SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:remaster(?:ed)?|version|edit|mix|remix|live|acoustic|unplugged|instrumental|single|mono|stereo|soundtrack|reprise|demo)\b",
    )
    .unwrap()
});
static CREDIT_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[,;/&+]\s*|\s+(?:feat\.?|ft\.?|featuring|x)\s+").unwrap()
});

/// One song returned by a YouTube Music search.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoHit {
    pub video_id: String,
    pub title: String,
    /// The whole artist credit, such as "A & B".
    pub artist: String,
    pub album: String,
    pub duration_sec: Option<f64>,
}

/// What is known about the local file.
#[derive(Debug, Clone, Copy)]
pub struct VideoTarget<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration_sec: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoPick {
    pub hit: VideoHit,
    /// Safe to link without asking.
    pub sure: bool,
}

/// Lower-cases and drops punctuation and Latin accents. Marks in other scripts are kept,
/// because in Devanagari or Tamil they carry the vowels.
fn normalize(text: &str) -> String {
    let folded: String = text
        .replace('&', " and ")
        .nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c) && !matches!(c, '\'' | '’'))
        .flat_map(char::to_lowercase)
        .map(|c| {
            if c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        0.0
    } else if a == b {
        1.0
    } else {
        normalized_damerau_levenshtein(a, b)
    }
}

/// The song's name without featured artists, bracketed notes or release suffixes.
pub fn core_title(title: &str) -> String {
    let plain = FROM_NOTE_RE.replace_all(title, " ");
    let named = match plain.split_once(" - ") {
        Some((name, suffix)) if SUFFIX_RE.is_match(suffix) => name,
        _ => &plain,
    };
    let core = clean_search_title(named);
    if normalize(&core).is_empty() {
        title.trim().to_string()
    } else {
        core
    }
}

fn version_words(title: &str) -> BTreeSet<&'static str> {
    let padded = format!(" {} ", normalize(&FROM_NOTE_RE.replace_all(title, " ")));
    VERSION_WORDS
        .iter()
        .filter(|(word, _)| padded.contains(&format!(" {word} ")))
        .map(|(_, tag)| *tag)
        .collect()
}

/// Whether the title or album says this was performed live.
fn sounds_live(title: &str, album: &str) -> bool {
    let words = version_words(title);
    let album = format!(" {} ", normalize(album));
    words.contains("live")
        || words.contains("unplugged")
        || album.contains(" live ")
        || album.contains(" unplugged ")
}

fn numbers(text: &str) -> BTreeSet<String> {
    normalize(text)
        .split(' ')
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

fn credit_names(artist: &str) -> Vec<String> {
    std::iter::once(artist)
        .chain(CREDIT_SPLIT_RE.split(artist))
        .map(normalize)
        .map(|n| n.strip_prefix("the ").map(str::to_string).unwrap_or(n))
        .filter(|n| !n.is_empty())
        .collect()
}

/// The closest agreement between any two credited names, or `None` if a side names nobody.
fn artist_similarity(a: &str, b: &str) -> Option<f64> {
    let (a, b) = (credit_names(a), credit_names(b));
    a.iter()
        .flat_map(|x| b.iter().map(move |y| similarity(x, y)))
        .max_by(f64::total_cmp)
}

struct Scored {
    sure: bool,
    score: f64,
}

/// `None` when the hit is a different recording from the target.
fn score(target: VideoTarget, hit: &VideoHit, rank: usize, limit_sec: f64) -> Option<Scored> {
    let (wanted, found) = (core_title(target.title), core_title(&hit.title));
    let title = similarity(&normalize(&wanted), &normalize(&found));
    let artist = artist_similarity(target.artist, &hit.artist);
    let apart = match (target.duration_sec, hit.duration_sec) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 => Some((a - b).abs()),
        _ => None,
    };

    let another_recording = title < TITLE_FLOOR
        || artist.is_some_and(|s| s < ARTIST_FLOOR)
        || apart.is_some_and(|d| d > limit_sec)
        || version_words(target.title) != version_words(&hit.title)
        || numbers(&wanted) != numbers(&found)
        || detect_part_number_mismatch(target.title, &hit.title).is_some();
    if another_recording {
        return None;
    }

    // A live album can hold titles that do not say "live".
    let live_doubt = !hit.album.is_empty()
        && !target.album.trim().is_empty()
        && sounds_live(target.title, target.album) != sounds_live(&hit.title, &hit.album);
    let sure = title >= TITLE_SURE
        && artist.is_some_and(|s| s >= ARTIST_SURE)
        && apart.is_some_and(|d| d <= SURE_LENGTH_SEC)
        && !live_doubt;

    let length = apart.map_or(0.0, |d| 1.0 - d / (limit_sec + 1.0));
    let album = similarity(&normalize(target.album), &normalize(&hit.album));
    let score = 0.40 * title + 0.30 * artist.unwrap_or(0.0) + 0.25 * length + 0.05 * album
        - 0.002 * rank as f64;
    Some(Scored { sure, score })
}

/// The best hit for the target, or `None` when no hit is plausibly the same recording.
/// `hits` are in search order, and `tolerance_sec` is the user's allowed length difference.
pub fn pick_video(target: VideoTarget, hits: &[VideoHit], tolerance_sec: f64) -> Option<VideoPick> {
    let limit_sec = tolerance_sec.max(SURE_LENGTH_SEC);
    hits.iter()
        .enumerate()
        .filter_map(|(rank, hit)| score(target, hit, rank, limit_sec).map(|s| (s, hit)))
        .max_by(|(a, _), (b, _)| a.sure.cmp(&b.sure).then(a.score.total_cmp(&b.score)))
        .map(|(s, hit)| VideoPick {
            hit: hit.clone(),
            sure: s.sure,
        })
}
