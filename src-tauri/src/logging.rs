use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 512 * 1024;
const MAX_LINE_LEN: usize = 1024;

#[derive(Debug)]
struct LogSink {
    path: PathBuf,
    backup_path: PathBuf,
}

static LOG_SINK: OnceLock<Mutex<LogSink>> = OnceLock::new();
static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();

fn format_utc_timestamp(now: SystemTime) -> String {
    let Ok(dur) = now.duration_since(UNIX_EPOCH) else {
        return "1970-01-01 00:00:00.000".to_string();
    };
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);

    // Civil-from-days conversion (Howard Hinnant algorithm) in proleptic Gregorian calendar
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    let hour = secs_of_day / 3600;
    let min = (secs_of_day % 3600) / 60;
    let sec = secs_of_day % 60;
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}.{millis:03}")
}

fn redact_sensitive_segments(text: &str) -> String {
    // Scrub header-style and key=value secrets before any log line touches disk.
    let sensitive_prefixes = [
        "cookie:",
        "set-cookie:",
        "authorization:",
        "x-api-key:",
        "bearer ",
        "sapisidhash ",
        "sapisid=",
        "__secure-1papisid=",
        "__secure-3papisid=",
        "__secure-1psid=",
        "__secure-3psid=",
        "sid=",
        "hsid=",
        "ssid=",
        "login_info=",
        "api_key=",
        "apikey=",
        "api-key=",
        "access_token=",
        "token=",
        "secret=",
        "password=",
        "key=",
    ];

    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < text.len() {
        let rest_lower = &lower[i..];
        if let Some(matched) = sensitive_prefixes
            .iter()
            .find(|p| rest_lower.starts_with(**p))
        {
            // Emit the key label itself, then redact until whitespace, ';', '&', or '"'
            out.push_str(&text[i..i + matched.len()]);
            if matched.ends_with(':') || matched.ends_with(' ') {
                out.push_str("[REDACTED]");
                // Rest of line or header segment is sensitive
                let tail = &text[i + matched.len()..];
                let end_rel = tail
                    .find(['\n', '\r'])
                    .unwrap_or(tail.len());
                i += matched.len() + end_rel;
            } else {
                out.push_str("[REDACTED]");
                let tail = &text[i + matched.len()..];
                let end_rel = tail
                    .find(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '"' | '\''))
                    .unwrap_or(tail.len());
                i += matched.len() + end_rel;
            }
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Normalizes whitespace/newlines and strips potential credentials or cookies from log messages.
pub fn sanitize_log_message(msg: &str) -> String {
    let single_line: String = msg
        .chars()
        .map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c })
        .collect();
    let redacted = redact_sensitive_segments(single_line.trim());
    if redacted.len() <= MAX_LINE_LEN {
        return redacted;
    }
    let mut end = MAX_LINE_LEN;
    while end > 0 && !redacted.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...(truncated)", &redacted[..end])
}

pub fn write_log_line_to_paths(
    path: &Path,
    backup_path: &Path,
    level: &str,
    scope: &str,
    msg: &str,
) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_BYTES {
            let _ = fs::remove_file(backup_path);
            let _ = fs::rename(path, backup_path);
        }
    }
    let ts = format_utc_timestamp(SystemTime::now());
    let clean_scope = scope
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
        .take(32)
        .collect::<String>();
    let safe_msg = sanitize_log_message(msg);
    let line = format!("[{ts}] [{level}] [{clean_scope}] {safe_msg}\n");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn init(user_data_dir: &Path) -> PathBuf {
    let log_dir = user_data_dir.join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("app.log");
    let backup_path = log_dir.join("app.log.1");
    let _ = LOG_SINK.get_or_init(|| {
        Mutex::new(LogSink {
            path: log_path.clone(),
            backup_path,
        })
    });
    log_path
}

pub fn log_file_path() -> Option<PathBuf> {
    LOG_SINK
        .get()
        .and_then(|m| m.lock().ok().map(|s| s.path.clone()))
}

pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.get_or_init(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown>".to_string());
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "<non-string panic payload>".to_string()
            };
            error("panic", &format!("Panic at {loc}: {payload}"));
            prev(info);
        }));
    });
}

fn write_record(level: &str, scope: &str, msg: &str) {
    let Some(sink) = LOG_SINK.get() else {
        return;
    };
    if let Ok(guard) = sink.lock() {
        write_log_line_to_paths(&guard.path, &guard.backup_path, level, scope, msg);
    }
}

pub fn info(scope: &str, msg: &str) {
    write_record("INFO", scope, msg);
}

pub fn warn(scope: &str, msg: &str) {
    write_record("WARN", scope, msg);
}

pub fn error(scope: &str, msg: &str) {
    write_record("ERROR", scope, msg);
}
