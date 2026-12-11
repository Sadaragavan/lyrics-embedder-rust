use sha2::{Digest, Sha256};

use super::parser::strip_word_timestamps;

pub const REMOVED_LYRICS_MAX_RECORDS: usize = 5000;

pub fn compute_lyric_fingerprint(raw_lyrics: &str) -> String {
    let normalized_lines: Vec<String> = raw_lyrics
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(strip_word_timestamps)
        .map(|l| {
            // Strip leading LRC timestamps when computing content fingerprint
            let mut s = l.trim();
            while let Some(rest) = s.strip_prefix('[') {
                if let Some(close) = rest.find(']') {
                    s = rest[close + 1..].trim();
                } else {
                    break;
                }
            }
            s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
        })
        .filter(|l| !l.is_empty())
        .collect();

    let mut hasher = Sha256::new();
    hasher.update(normalized_lines.join("\n").as_bytes());
    hex::encode(hasher.finalize())
}

pub fn extract_snippet_lines(raw_lyrics: &str) -> Vec<String> {
    let mut snippets = Vec::new();
    let mut chars = 0usize;
    for line in raw_lyrics.replace("\r\n", "\n").split('\n') {
        let mut s = line.trim();
        while let Some(rest) = s.strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                s = rest[close + 1..].trim();
            } else {
                break;
            }
        }
        let plain = strip_word_timestamps(s).trim().to_string();
        if plain.is_empty() {
            continue;
        }
        snippets.push(plain.clone());
        chars += plain.chars().count();
        if snippets.len() >= 4 || chars >= 120 {
            break;
        }
    }
    snippets
}
