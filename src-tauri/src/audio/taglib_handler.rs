use std::fs::File;
use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v2::{Frame, FrameId, Id3v2Tag, Id3v2Version, UnsynchronizedTextFrame};
use lofty::mp4::{Atom, AtomData, AtomIdent, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisComments};
use lofty::prelude::{Accessor, ItemKey};
use lofty::tag::{items::UNKNOWN_LANGUAGE, Tag, TagExt, TagType};
use lofty::TextEncoding;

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
    upper.starts_with("LYRICS")
        || upper == "UNSYNCEDLYRICS"
        || upper == "SYNCEDLYRICS"
        || upper == "USLT"
        || upper == "SYLT"
}

fn extract_lyrics_from_tag(
    tag: &Tag,
    primary: &mut Option<String>,
    extras: &mut Vec<ExtraLyricTag>,
) {
    let canonical_uslt = |item: &lofty::tag::TagItem| {
        tag.tag_type() == lofty::tag::TagType::Id3v2
            && *item.key() == ItemKey::Lyrics
            && *item.lang() == UNKNOWN_LANGUAGE
            && item.description().is_empty()
    };
    let items = tag
        .items()
        .filter(|item| canonical_uslt(item))
        .chain(tag.items().filter(|item| !canonical_uslt(item)));
    for item in items {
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
    // A new lyrics-only ID3v2 tag must not mask fields still stored in ID3v1.
    let legacy = tagged.tag(TagType::Id3v1);
    let tags = || primary_tag.into_iter().chain(legacy);
    let text = |key| {
        tags().filter_map(|tag| tag.get_string(&key))
            .find(|value| !value.trim().is_empty())
            .unwrap_or_default().to_owned()
    };
    let metadata = TrackMetadata {
        title: text(ItemKey::TrackTitle),
        artist: text(ItemKey::TrackArtist),
        album: text(ItemKey::AlbumTitle),
        album_artist: text(ItemKey::AlbumArtist),
        duration_sec,
        track_number: tags().find_map(Accessor::track),
        year: tags().find_map(Accessor::year),
    };

    let mut embedded_lyrics_raw: Option<String> = None;
    let mut extra_lyric_tags: Vec<ExtraLyricTag> = Vec::new();

    if format != AudioFormat::Wav {
        if let Some(pt) = tagged.primary_tag() {
            extract_lyrics_from_tag(pt, &mut embedded_lyrics_raw, &mut extra_lyric_tags);
        }
        for t in tagged.tags() {
            if tagged
                .primary_tag()
                .is_some_and(|p| p.tag_type() == t.tag_type())
            {
                continue;
            }
            extract_lyrics_from_tag(t, &mut embedded_lyrics_raw, &mut extra_lyric_tags);
        }

        // If primary wasn't found under ItemKey::Lyrics, promote UNSYNCEDLYRICS if present.
        if embedded_lyrics_raw.is_none() {
            if let Some(pos) = extra_lyric_tags.iter().position(|e| {
                e.key.eq_ignore_ascii_case("UNSYNCEDLYRICS") || e.key.eq_ignore_ascii_case("LYRICS")
            }) {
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
            bytes.splice(
                next..next,
                [0x81u8, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00],
            );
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
    let lyrics = lyrics_raw.trim();
    let options = ParseOptions::new().read_properties(false);
    let write_options = WriteOptions::new();
    // Edit the format-specific tags. Converting through `Tag` loses native values and frames.
    match format {
        AudioFormat::Wav => anyhow::bail!("WAV files use .lrc sidecars."),
        AudioFormat::M4a => {
            let audio = Mp4File::read_from(&mut File::open(target_path)?, options)?;
            let mut tag = audio.ilst().cloned().unwrap_or_default();
            let main = AtomIdent::Fourcc(*b"\xa9lyr");
            let mut values = Vec::new();
            if !lyrics.is_empty() {
                values.push(AtomData::UTF8(lyrics.to_string()));
            }
            if !remove_extra_lyric_tags {
                values.extend(
                    tag.get(&main)
                        .into_iter()
                        .flat_map(Atom::data)
                        .skip(1)
                        .cloned(),
                );
            }
            tag.retain(|atom| match atom.ident() {
                AtomIdent::Freeform { name, .. } => {
                    !remove_extra_lyric_tags || !is_extra_lyric_key(name)
                }
                id => *id != main,
            });
            if let Some(atom) = Atom::from_collection(main, values) {
                tag.insert(atom);
            }
            tag.save_to_path(target_path, write_options)?;
            let reread = Mp4File::read_from(&mut File::open(target_path)?, options)?;
            verify_tag(reread.ilst(), &tag, write_options)?;
        }
        AudioFormat::Mp3 => {
            let audio = MpegFile::read_from(&mut File::open(target_path)?, options)?;
            let mut tag = audio.id3v2().cloned().unwrap_or_default();
            let is_v23 = tag.original_version() == Id3v2Version::V3;
            let write_options = WriteOptions::new().use_id3v23(is_v23);
            if is_v23 {
                normalize_empty_picture_encodings(&mut tag)?;
            }
            edit_id3_lyrics(&mut tag, lyrics, remove_extra_lyric_tags);
            tag.save_to_path(target_path, write_options)?;

            let mut ape = audio.ape().cloned();
            if let Some(tag) = ape.as_mut().filter(|_| remove_extra_lyric_tags) {
                let keys: Vec<_> = (&*tag)
                    .into_iter()
                    .map(|item| item.key())
                    .filter(|key| is_extra_lyric_key(key))
                    .map(str::to_owned)
                    .collect();
                for key in &keys {
                    tag.remove(key);
                }
                if !keys.is_empty() {
                    tag.save_to_path(target_path, write_options)?;
                }
            }
            let reread = MpegFile::read_from(&mut File::open(target_path)?, options)?;
            let expected_ids = (&tag).into_iter().map(Frame::id_str);
            let actual_ids = reread.id3v2().into_iter().flatten().map(Frame::id_str);
            anyhow::ensure!(
                expected_ids.eq(actual_ids),
                "ID3 frames changed during the lyric write."
            );
            verify_tag(reread.id3v2(), &tag, write_options)?;
            if reread.ape().filter(|tag| !tag.is_empty())
                != ape.as_ref().filter(|tag| !tag.is_empty())
                || reread.id3v1() != audio.id3v1()
            {
                anyhow::bail!("Secondary MP3 tags changed during the lyric write.");
            }
        }
        AudioFormat::Flac => {
            let audio = FlacFile::read_from(&mut File::open(target_path)?, options)?;
            let mut tag = audio.vorbis_comments().cloned().unwrap_or_default();
            edit_vorbis_lyrics(&mut tag, lyrics, remove_extra_lyric_tags);
            for (picture, info) in audio.pictures() {
                tag.insert_picture(picture.clone(), Some(*info))?;
            }
            ensure_flac_end_padding(target_path)?;
            tag.save_to_path(target_path, write_options)?;
            let reread = FlacFile::read_from(&mut File::open(target_path)?, options)?;
            let mut verified = reread.vorbis_comments().cloned().unwrap_or_default();
            for (picture, info) in reread.pictures() {
                verified.insert_picture(picture.clone(), Some(*info))?;
            }
            verify_tag(Some(&verified), &tag, write_options)?;
        }
        AudioFormat::Opus => {
            let audio = OpusFile::read_from(&mut File::open(target_path)?, options)?;
            let mut tag = audio.vorbis_comments().clone();
            edit_vorbis_lyrics(&mut tag, lyrics, remove_extra_lyric_tags);
            tag.save_to_path(target_path, write_options)?;
            let reread = OpusFile::read_from(&mut File::open(target_path)?, options)?;
            verify_tag(Some(reread.vorbis_comments()), &tag, write_options)?;
        }
    }
    Ok(())
}

fn edit_vorbis_lyrics(tag: &mut VorbisComments, lyrics: &str, remove_extras: bool) {
    let mut secondary_values = Vec::new();
    if remove_extras {
        let keys: Vec<_> = tag
            .items()
            .filter(|(key, _)| is_extra_lyric_key(key))
            .map(|(key, _)| key.to_string())
            .collect();
        for key in keys {
            drop(tag.remove(&key));
        }
    } else {
        secondary_values = tag.remove("LYRICS").skip(1).collect();
    }
    if !lyrics.is_empty() {
        tag.push("LYRICS".to_string(), lyrics.to_string());
    }
    for value in secondary_values {
        tag.push("LYRICS".to_string(), value);
    }
}

fn normalize_empty_picture_encodings(tag: &mut Id3v2Tag) -> anyhow::Result<()> {
    // Lofty 0.22 writes only one NUL for an absent APIC description. That is
    // valid for Latin-1, but UTF-16 requires a BOM and a two-byte terminator.
    let needs_fix = |frame: &Frame<'_>| {
        matches!(frame, Frame::Picture(pic) if pic.encoding != TextEncoding::Latin1
            && pic.picture.description().is_none())
    };
    if !(&*tag).into_iter().any(needs_fix) {
        return Ok(());
    }
    let pictures: Vec<_> = tag.remove(&FrameId::Valid("APIC".into())).collect();
    for mut frame in pictures {
        if let Frame::Picture(pic) = &mut frame {
            if pic.picture.description().is_none() {
                pic.encoding = TextEncoding::Latin1;
            }
        }
        anyhow::ensure!(tag.insert(frame).is_none(), "Conflicting ID3 picture frames.");
    }
    Ok(())
}

fn edit_id3_lyrics(tag: &mut Id3v2Tag, lyrics: &str, remove_extras: bool) {
    let is_primary = |frame: &Frame<'_>| {
        matches!(frame, Frame::UnsynchronizedText(text)
        if text.language == UNKNOWN_LANGUAGE && text.description.is_empty())
    };
    let primary = (&*tag).into_iter().position(is_primary).or_else(|| {
        (&*tag)
            .into_iter()
            .position(|frame| matches!(frame, Frame::UnsynchronizedText(_)))
    });
    let mut index = 0;
    tag.retain(|frame| {
        let keep = Some(index) != primary
            && !(remove_extras
                && match frame {
                    Frame::UserText(text) => is_extra_lyric_key(&text.description),
                    _ => matches!(frame.id_str(), "USLT" | "SYLT"),
                });
        index += 1;
        keep
    });
    if !lyrics.is_empty() {
        tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
            TextEncoding::UTF8,
            UNKNOWN_LANGUAGE,
            String::new(),
            lyrics.to_string(),
        )));
    }
}

fn verify_tag<T: TagExt>(
    actual: Option<&T>,
    expected: &T,
    options: WriteOptions,
) -> anyhow::Result<()>
where
    T::Err: Into<anyhow::Error>,
{
    let mut expected_bytes = Vec::new();
    let mut actual_bytes = Vec::new();
    if !expected.is_empty() {
        expected
            .dump_to(&mut expected_bytes, options)
            .map_err(Into::into)?;
    }
    if let Some(actual) = actual.filter(|tag| !tag.is_empty()) {
        actual
            .dump_to(&mut actual_bytes, options)
            .map_err(Into::into)?;
    }
    anyhow::ensure!(
        actual_bytes == expected_bytes,
        "Native tag verification failed after writing lyrics."
    );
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
