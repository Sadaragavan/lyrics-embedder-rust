use std::path::Path;

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey};
use lofty::tag::{ItemValue, Tag, TagItem};

use crate::types::{AudioFormat, ExtraLyricTag, TrackMetadata};

use super::path_auth::detect_audio_format;

#[derive(Debug, Clone)]
pub struct AudioTagReadResult {
    pub format: AudioFormat,
    pub metadata: TrackMetadata,
    pub embedded_lyrics_raw: Option<String>,
    pub extra_lyric_tags: Vec<ExtraLyricTag>,
}

fn is_extra_lyric_key(key_str: &str) -> bool {
    let upper = key_str.to_ascii_uppercase();
    upper.contains("LYRICS") || upper.starts_with("USLT") || upper.starts_with("SYLT")
}

fn extract_lyrics_from_tag(tag: &Tag, primary: &mut Option<String>, extras: &mut Vec<ExtraLyricTag>) {
    for item in tag.items() {
        let Some(val) = item.value().text() else {
            continue;
        };
        let text = val.trim_end_matches('\0').to_string();
        if text.trim().is_empty() {
            continue;
        }
        match item.key() {
            ItemKey::Lyrics => {
                if primary.is_none() {
                    *primary = Some(text);
                } else {
                    extras.push(ExtraLyricTag {
                        key: format!("{:?}:LYRICS", tag.tag_type()),
                        value: text,
                    });
                }
            }
            ItemKey::Unknown(k) if is_extra_lyric_key(k) => {
                extras.push(ExtraLyricTag {
                    key: k.clone(),
                    value: text,
                });
            }
            _ => {}
        }
    }
}

pub fn read_audio_tags(file_path: &Path) -> anyhow::Result<AudioTagReadResult> {
    let format = detect_audio_format(file_path)
        .ok_or_else(|| anyhow::anyhow!("Unsupported audio format: {}", file_path.display()))?;

    let tagged = lofty::read_from_path(file_path)?;
    let props = tagged.properties();
    let duration_sec = props.duration().as_secs_f64();

    let primary_tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let metadata = if let Some(t) = primary_tag {
        TrackMetadata {
            title: t.title().map(|s| s.to_string()).unwrap_or_default(),
            artist: t.artist().map(|s| s.to_string()).unwrap_or_default(),
            album: t.album().map(|s| s.to_string()).unwrap_or_default(),
            album_artist: t
                .get_string(&ItemKey::AlbumArtist)
                .map(str::to_string)
                .unwrap_or_default(),
            duration_sec,
            track_number: t.track(),
            year: t.year(),
        }
    } else {
        TrackMetadata {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            duration_sec,
            track_number: None,
            year: None,
        }
    };

    let mut embedded_lyrics_raw: Option<String> = None;
    let mut extra_lyric_tags: Vec<ExtraLyricTag> = Vec::new();

    if format != AudioFormat::Wav {
        if let Some(pt) = tagged.primary_tag() {
            extract_lyrics_from_tag(pt, &mut embedded_lyrics_raw, &mut extra_lyric_tags);
        }
        for t in tagged.tags() {
            if primary_tag.is_some_and(|p| p.tag_type() == t.tag_type()) {
                continue;
            }
            extract_lyrics_from_tag(t, &mut embedded_lyrics_raw, &mut extra_lyric_tags);
        }

        // If primary wasn't found under ItemKey::Lyrics, promote UNSYNCEDLYRICS if present.
        if embedded_lyrics_raw.is_none() {
            if let Some(pos) = extra_lyric_tags
                .iter()
                .position(|e| e.key.eq_ignore_ascii_case("UNSYNCEDLYRICS") || e.key.eq_ignore_ascii_case("LYRICS"))
            {
                embedded_lyrics_raw = Some(extra_lyric_tags.remove(pos).value);
            }
        }
    }

    Ok(AudioTagReadResult {
        format,
        metadata,
        embedded_lyrics_raw,
        extra_lyric_tags,
    })
}

/// Guard against lofty 0.22 `flac::write` panicking when appending preferred padding
/// onto a FLAC stream whose metadata blocks lack a trailing PADDING block.
fn ensure_flac_end_padding(target_path: &Path) -> anyhow::Result<()> {
    let mut bytes = std::fs::read(target_path)?;
    if bytes.len() < 8 || &bytes[0..4] != b"fLaC" {
        return Ok(());
    }
    let mut pos = 4usize;
    while pos + 4 <= bytes.len() {
        let header = bytes[pos];
        let is_last = (header & 0x80) != 0;
        let block_type = header & 0x7F;
        let size = ((bytes[pos + 1] as usize) << 16)
            | ((bytes[pos + 2] as usize) << 8)
            | (bytes[pos + 3] as usize);
        let next = pos + 4 + size;
        if next > bytes.len() {
            return Ok(());
        }
        if is_last {
            if block_type == 1 {
                return Ok(());
            }
            bytes[pos] = block_type;
            bytes.splice(next..next, [0x81u8, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00]);
            std::fs::write(target_path, &bytes)?;
            return Ok(());
        }
        pos = next;
    }
    Ok(())
}

pub fn write_audio_lyrics_to_file(
    target_path: &Path,
    lyrics_raw: &str,
    remove_extra_lyric_tags: bool,
) -> anyhow::Result<()> {
    let format = detect_audio_format(target_path)
        .ok_or_else(|| anyhow::anyhow!("Unsupported audio format: {}", target_path.display()))?;
    if format == AudioFormat::Wav {
        anyhow::bail!("WAV files cannot embed LYRICS tags safely; save as .lrc sidecar.");
    }
    if format == AudioFormat::Flac {
        ensure_flac_end_padding(target_path)?;
    }

    let mut tagged = lofty::read_from_path(target_path)?;
    let primary_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(primary_type));
    }

    let trimmed = lyrics_raw.trim();
    let tag_types: Vec<_> = tagged.tags().iter().map(|t| t.tag_type()).collect();

    for tt in tag_types {
        let Some(tag) = tagged.tag_mut(tt) else {
            continue;
        };
        let mut preserved_extra_lyrics: Vec<TagItem> = Vec::new();
        let mut lyrics_seen = 0usize;

        if !remove_extra_lyric_tags {
            for item in tag.items() {
                if *item.key() == ItemKey::Lyrics {
                    if lyrics_seen > 0 {
                        preserved_extra_lyrics.push(item.clone());
                    }
                    lyrics_seen += 1;
                } else if let ItemKey::Unknown(k) = item.key() {
                    if is_extra_lyric_key(k.as_str()) {
                        preserved_extra_lyrics.push(item.clone());
                    }
                }
            }
        }

        tag.remove_key(&ItemKey::Lyrics);
        let unknown_lyric_keys: Vec<ItemKey> = tag
            .items()
            .filter_map(|item| match item.key() {
                ItemKey::Unknown(k) if is_extra_lyric_key(k.as_str()) => {
                    Some(ItemKey::Unknown(k.clone()))
                }
                _ => None,
            })
            .collect();
        for uk in unknown_lyric_keys {
            tag.remove_key(&uk);
        }

        if tag.tag_type() == primary_type && !trimmed.is_empty() {
            tag.insert(TagItem::new(
                ItemKey::Lyrics,
                ItemValue::Text(trimmed.to_string()),
            ));
        }
        for extra in preserved_extra_lyrics {
            tag.push(extra);
        }
    }

    tagged.save_to_path(target_path, WriteOptions::default())?;
    Ok(())
}

pub fn verify_written_audio_lyrics(
    temp_path: &Path,
    expected_lyrics: &str,
    removed_extras: bool,
) -> anyhow::Result<bool> {
    let read_back = read_audio_tags(temp_path)?;
    let expected = expected_lyrics.trim();
    let actual = read_back
        .embedded_lyrics_raw
        .as_deref()
        .map(str::trim)
        .unwrap_or("");
    if actual != expected {
        return Ok(false);
    }
    if removed_extras && !read_back.extra_lyric_tags.is_empty() {
        return Ok(false);
    }
    Ok(true)
}
