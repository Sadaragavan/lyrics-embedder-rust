use std::collections::BTreeMap;

use crate::types::{
    CandidateColumnTargetRole, CandidateLayerColumn, LyricDocument, LyricLayerRole, LyricLine,
    LyricType,
};

use super::parser::{
    extract_credit_notes, format_lrc_timestamp, parse_lyrics, reorder_by_role_priority,
    serialize_lyrics,
};

pub struct LayerAssemblyResult {
    pub raw_lyrics: String,
    pub lyric_type: LyricType,
    pub layers: Vec<CandidateLayerColumn>,
    pub credit_notes: Vec<String>,
}

fn merge_timed_layer(
    rows: &mut BTreeMap<i64, Vec<(String, LyricLayerRole)>>,
    doc: &LyricDocument,
    role: LyricLayerRole,
) {
    for line in &doc.lines {
        let Some(ts) = line.time_ms else {
            continue;
        };
        let text = line.texts.first().map(|s| s.trim()).unwrap_or("");
        if text.is_empty() && role != LyricLayerRole::Primary {
            continue;
        }
        // Match within nearest 150ms key if primary row already exists near ts
        let target_ts = if role == LyricLayerRole::Primary {
            ts
        } else {
            rows.keys()
                .min_by_key(|&&k| (k - ts).abs())
                .copied()
                .filter(|&k| (k - ts).abs() <= 150)
                .unwrap_or(ts)
        };
        rows.entry(target_ts)
            .or_default()
            .push((text.to_string(), role));
    }
}

pub fn assemble_multilayer_candidate(
    primary_raw: &str,
    translation_raw: Option<&str>,
    romanization_raw: Option<&str>,
) -> LayerAssemblyResult {
    let mut credits = Vec::new();
    let (clean_primary, c1) = extract_credit_notes(primary_raw);
    credits.extend(c1);

    let clean_trans = translation_raw.map(|t| {
        let (c, notes) = extract_credit_notes(t);
        credits.extend(notes);
        c
    });
    let clean_roma = romanization_raw.map(|r| {
        let (c, notes) = extract_credit_notes(r);
        credits.extend(notes);
        c
    });

    let primary_doc = parse_lyrics(&clean_primary);
    let mut layers = vec![CandidateLayerColumn {
        id: "primary".to_string(),
        label: "Primary".to_string(),
        suggested_role: CandidateColumnTargetRole::Primary,
        raw_lyrics: serialize_lyrics(&primary_doc, true),
        document: primary_doc.clone(),
    }];

    let mut rows: BTreeMap<i64, Vec<(String, LyricLayerRole)>> = BTreeMap::new();
    merge_timed_layer(&mut rows, &primary_doc, LyricLayerRole::Primary);

    if let Some(ref tr_raw) = clean_trans {
        let tr_doc = parse_lyrics(tr_raw);
        if !tr_doc.lines.is_empty() {
            merge_timed_layer(&mut rows, &tr_doc, LyricLayerRole::Translation);
            layers.push(CandidateLayerColumn {
                id: "translation".to_string(),
                label: "Translation".to_string(),
                suggested_role: CandidateColumnTargetRole::Translation,
                raw_lyrics: serialize_lyrics(&tr_doc, true),
                document: tr_doc,
            });
        }
    }

    if let Some(ref ro_raw) = clean_roma {
        let ro_doc = parse_lyrics(ro_raw);
        if !ro_doc.lines.is_empty() {
            merge_timed_layer(&mut rows, &ro_doc, LyricLayerRole::Romanization);
            layers.push(CandidateLayerColumn {
                id: "romanization".to_string(),
                label: "Romanization".to_string(),
                suggested_role: CandidateColumnTargetRole::Romanization,
                raw_lyrics: serialize_lyrics(&ro_doc, true),
                document: ro_doc,
            });
        }
    }

    if rows.is_empty() {
        return LayerAssemblyResult {
            raw_lyrics: serialize_lyrics(&primary_doc, true),
            lyric_type: primary_doc.lyric_type,
            layers,
            credit_notes: credits,
        };
    }

    let mut lines: Vec<LyricLine> = Vec::new();
    let mut out_lines_raw: Vec<String> = Vec::new();
    for (ts, entries) in rows {
        let raw_texts: Vec<String> = entries.iter().map(|(t, _)| t.clone()).collect();
        let raw_roles: Vec<LyricLayerRole> = entries.iter().map(|(_, r)| *r).collect();
        let (texts, roles) = reorder_by_role_priority(&raw_texts, &raw_roles);
        for t in &texts {
            out_lines_raw.push(format!("{}{}", format_lrc_timestamp(ts), t));
        }
        lines.push(LyricLine {
            time_ms: Some(ts),
            texts,
            roles: Some(roles),
            unconfirmed: None,
        });
    }

    let merged_raw = out_lines_raw.join("\n");
    let combined_doc = parse_lyrics(&merged_raw);
    let _ = lines;
    LayerAssemblyResult {
        raw_lyrics: merged_raw,
        lyric_type: combined_doc.lyric_type,
        layers,
        credit_notes: credits,
    }
}
