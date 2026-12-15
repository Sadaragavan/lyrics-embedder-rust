pub mod fingerprint;
pub mod layer_builder;
pub mod matching;
pub mod parser;
pub mod ttml;
pub mod video_match;

pub use fingerprint::{
    compute_lyric_fingerprint, extract_snippet_lines, REMOVED_LYRICS_MAX_RECORDS,
};
pub use layer_builder::assemble_multilayer_candidate;
pub use matching::{
    build_evaluated_candidate, clean_search_title, deduplicate_and_sort_candidates, PriorityRanks,
    check_timestamp_sanity, detect_part_number_mismatch, extract_part_numbers,
    split_artist_credits, EvaluatedCandidateDraft,
};
pub use parser::{
    attach_line_roles, detect_line_roles, extract_credit_notes, extract_line_roles,
    format_lrc_timestamp, format_word_timestamp, has_word_timestamps, parse_lyrics,
    reorder_by_role_priority, serialize_lyrics, strip_word_timestamps,
};
pub use ttml::parse_ttml_to_lrc;
pub use video_match::{core_title, pick_video, VideoHit, VideoPick, VideoTarget};
