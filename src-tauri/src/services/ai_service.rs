use serde_json::{json, Value};

use crate::persistence::{validate_ai_base_url, ResolvedSecrets};
use crate::providers::http_client::ProviderHttpClient;
use crate::types::{
    AiSettings, AiTransformLineOutput, AiTransformMode, AiTransformRequest, AiTransformResult,
};

pub async fn run_ai_transform(
    req: AiTransformRequest,
    ai_config: &AiSettings,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> anyhow::Result<AiTransformResult> {
    let base_url = validate_ai_base_url(&ai_config.base_url)
        .ok_or_else(|| anyhow::anyhow!("Invalid AI API base URL (HTTPS remote or loopback HTTP only)."))?;
    let api_key = secrets
        .ai_api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("OpenAI-compatible AI API key is not configured."))?;

    if req.lines.is_empty() {
        return Ok(AiTransformResult {
            track_id: req.track_id,
            mode: req.mode,
            lines: Vec::new(),
        });
    }

    let instruction = match req.mode {
        AiTransformMode::Translate => format!(
            "Translate each numbered lyric line into {}. Preserve line count and index alignment strictly. Return JSON object with key \"lines\": [{{\"index\": number, \"output\": string}}].",
            req.target_language.as_deref().unwrap_or(&ai_config.target_language)
        ),
        AiTransformMode::Romanize => {
            "Convert each numbered lyric line into phonetic Latin romanization cleanly preserving spacing. Preserve line count and index alignment strictly. Return JSON object with key \"lines\": [{\"index\": number, \"output\": string}].".to_string()
        }
    };

    let endpoint = format!("{base_url}/chat/completions");
    let body = json!({
        "model": ai_config.model,
        "temperature": 0.2,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": instruction },
            { "role": "user", "content": serde_json::to_string(&json!({ "lines": req.lines }))? }
        ]
    });

    let raw = http
        .post_json_checked(
            &endpoint,
            &body,
            &[("Authorization", &format!("Bearer {api_key}"))],
            30_000,
        )
        .await?;

    let content = raw["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Unexpected AI completion payload."))?;
    let parsed: Value = serde_json::from_str(content)?;
    let arr = parsed["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("AI completion did not return a lines array."))?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let idx = item["index"].as_u64().unwrap_or(0) as usize;
        let text = item["output"].as_str().unwrap_or_default().to_string();
        out.push(AiTransformLineOutput { index: idx, output: text });
    }

    Ok(AiTransformResult {
        track_id: req.track_id,
        mode: req.mode,
        lines: out,
    })
}
