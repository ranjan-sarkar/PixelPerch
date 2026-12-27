//! AI quota / rate-limit usage reader (local-first, no credentials logged).
//!
//! Reads, in order of precedence:
//! 1. `<exe dir>\data\ai-usage.json` (user/hook/statusline override file)
//! 2. Codex / ChatGPT local session `rate_limits` numeric fields (`~/.codex/sessions/**/*.jsonl`)
//! 3. Optional `~/.claude/quota.json` or `usage.json`
//! 4. Optional `~/.gemini/quota.json` or `usage.json`

pub mod panel;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::ui::brand::Brand;

pub const OVERRIDE_FILE: &str = "ai-usage.json";

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderQuota {
    pub id: &'static str,
    pub name: &'static str,
    pub brand: Brand,
    pub percent: Option<f32>,
    pub label: String,
    pub resets: Option<String>,
    pub usage_url: &'static str,
}

#[derive(Deserialize, Default)]
struct QuotaEntry {
    #[serde(alias = "used_percent")]
    percent: Option<f32>,
    label: Option<String>,
    resets: Option<String>,
    resets_at: Option<i64>,
    window_minutes: Option<u32>,
}

#[derive(Deserialize, Default)]
struct OverrideFile {
    claude: Option<QuotaEntry>,
    chatgpt: Option<QuotaEntry>,
    codex: Option<QuotaEntry>,
    gemini: Option<QuotaEntry>,
}

pub fn override_path() -> Option<PathBuf> {
    Some(crate::config::data_dir().join(OVERRIDE_FILE))
}

/// Writes a starter `data\ai-usage.json` if it doesn't exist yet and returns its path.
pub fn ensure_override_file() -> Option<PathBuf> {
    let p = override_path()?;
    if !p.exists() {
        let _ = fs::create_dir_all(p.parent()?);
        let template = "{\n  \"claude\":  { \"percent\": 0, \"label\": \"5h window\", \"resets\": \"\" },\n  \"chatgpt\": { \"percent\": 0, \"label\": \"Weekly\",    \"resets\": \"\" },\n  \"gemini\":  { \"percent\": 0, \"label\": \"Daily\",     \"resets\": \"\" }\n}\n";
        let _ = fs::write(&p, template);
    }
    Some(p)
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn format_resets_at(ts: i64, now: i64) -> Option<String> {
    let diff = ts - now;
    if diff <= 0 {
        return None;
    }
    let mins = diff / 60;
    let hours = mins / 60;
    let days = hours / 24;
    if days > 0 {
        Some(format!("{}d {}h", days, hours % 24))
    } else if hours > 0 {
        Some(format!("{}h {}m", hours, mins % 60))
    } else {
        Some(format!("{}m", mins.max(1)))
    }
}

fn window_label(mins: u32) -> String {
    match mins {
        0 => String::new(),
        m if m >= 24 * 60 => {
            let days = m / (24 * 60);
            if days == 7 { "Weekly".into() } else { format!("{days}d window") }
        }
        m if m % 60 == 0 => format!("{}h window", m / 60),
        m => format!("{m}m window"),
    }
}

fn apply_entry(q: &mut ProviderQuota, e: QuotaEntry, now: i64) {
    if let Some(p) = e.percent.filter(|v| v.is_finite()) {
        q.percent = Some(p.clamp(0.0, 100.0));
    }
    if let Some(l) = e.label.filter(|s| !s.trim().is_empty()) {
        q.label = l.trim().to_string();
    } else if let Some(wm) = e.window_minutes {
        let wl = window_label(wm);
        if !wl.is_empty() {
            q.label = wl;
        }
    }
    if let Some(r) = e.resets.filter(|s| !s.trim().is_empty()) {
        q.resets = Some(r.trim().to_string());
    } else if let Some(ts) = e.resets_at {
        q.resets = format_resets_at(ts, now);
    }
}

fn parse_override(text: &str) -> OverrideFile {
    serde_json::from_str(text).unwrap_or_default()
}

/// Parses a single JSONL line from a Codex session looking strictly for numeric
/// `rate_limits.primary` fields. Never reads or retains prompt/message text.
fn parse_codex_rate_limit_line(line: &str) -> Option<QuotaEntry> {
    if !line.contains("rate_limits") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let rl = v.pointer("/payload/rate_limits/primary").or_else(|| v.pointer("/rate_limits/primary"))?;
    let used = rl.get("used_percent")?.as_f64()? as f32;
    let window_minutes = rl.get("window_minutes").and_then(|x| x.as_u64()).map(|x| x as u32);
    let resets_at = rl.get("resets_at").and_then(|x| x.as_i64());
    Some(QuotaEntry {
        percent: Some(used),
        label: None,
        resets: None,
        resets_at,
        window_minutes,
    })
}

fn newest_jsonl(dir: &Path, depth: u8) -> Option<(PathBuf, SystemTime)> {
    if depth == 0 {
        return None;
    }
    let mut best: Option<(PathBuf, SystemTime)> = None;
    let Ok(entries) = fs::read_dir(dir) else { return None };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        let cand = if meta.is_dir() {
            newest_jsonl(&path, depth - 1)
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jsonl")) {
            meta.modified().ok().map(|t| (path, t))
        } else {
            None
        };
        if let Some((p, t)) = cand {
            if best.as_ref().is_none_or(|(_, bt)| t > *bt) {
                best = Some((p, t));
            }
        }
    }
    best
}

fn read_codex_local(home: &Path) -> Option<QuotaEntry> {
    let sessions = home.join(".codex").join("sessions");
    let (file, _) = newest_jsonl(&sessions, 5)?;
    let data = fs::read_to_string(&file).ok()?;
    data.lines().rev().take(250).find_map(parse_codex_rate_limit_line)
}

fn read_provider_local(dir: &Path) -> Option<QuotaEntry> {
    for name in ["quota.json", "usage.json"] {
        let p = dir.join(name);
        if let Ok(text) = fs::read_to_string(&p)
            && let Ok(e) = serde_json::from_str::<QuotaEntry>(&text)
            && e.percent.is_some()
        {
            return Some(e);
        }
    }
    None
}

pub fn load() -> Vec<ProviderQuota> {
    let now = now_unix();
    let mut claude = ProviderQuota {
        id: "claude",
        name: "Claude",
        brand: Brand::Claude,
        percent: None,
        label: String::new(),
        resets: None,
        usage_url: "https://claude.ai/settings/usage",
    };
    let mut chatgpt = ProviderQuota {
        id: "chatgpt",
        name: "ChatGPT",
        brand: Brand::ChatGpt,
        percent: None,
        label: String::new(),
        resets: None,
        usage_url: "https://chatgpt.com/codex/settings/usage",
    };
    let mut gemini = ProviderQuota {
        id: "gemini",
        name: "Gemini",
        brand: Brand::Gemini,
        percent: None,
        label: String::new(),
        resets: None,
        usage_url: "https://aistudio.google.com/",
    };

    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        if let Some(e) = read_provider_local(&home.join(".claude")) {
            apply_entry(&mut claude, e, now);
        }
        if let Some(e) = read_codex_local(&home) {
            apply_entry(&mut chatgpt, e, now);
        }
        if let Some(e) = read_provider_local(&home.join(".gemini")) {
            apply_entry(&mut gemini, e, now);
        }
    }

    if let Some(text) = override_path().and_then(|p| fs::read_to_string(p).ok()) {
        let ov = parse_override(&text);
        if let Some(e) = ov.claude {
            apply_entry(&mut claude, e, now);
        }
        if let Some(e) = ov.chatgpt.or(ov.codex) {
            apply_entry(&mut chatgpt, e, now);
        }
        if let Some(e) = ov.gemini {
            apply_entry(&mut gemini, e, now);
        }
    }

    vec![claude, chatgpt, gemini]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_override_json_and_clamps_percent() {
        let json = r#"{
            "claude":  { "percent": 42.5, "label": "5h window", "resets": "2h 15m" },
            "codex":   { "used_percent": 110, "window_minutes": 10080 },
            "gemini":  { "percent": -5, "label": "Daily" }
        }"#;
        let ov = parse_override(json);
        let mut c = ProviderQuota { id: "claude", name: "Claude", brand: Brand::Claude, percent: None, label: String::new(), resets: None, usage_url: "" };
        apply_entry(&mut c, ov.claude.unwrap(), 1000);
        assert_eq!(c.percent, Some(42.5));
        assert_eq!(c.label, "5h window");
        assert_eq!(c.resets.as_deref(), Some("2h 15m"));

        let mut x = ProviderQuota { id: "chatgpt", name: "ChatGPT", brand: Brand::ChatGpt, percent: None, label: String::new(), resets: None, usage_url: "" };
        apply_entry(&mut x, ov.codex.unwrap(), 1000);
        assert_eq!(x.percent, Some(100.0));
        assert_eq!(x.label, "Weekly");

        let mut g = ProviderQuota { id: "gemini", name: "Gemini", brand: Brand::Gemini, percent: None, label: String::new(), resets: None, usage_url: "" };
        apply_entry(&mut g, ov.gemini.unwrap(), 1000);
        assert_eq!(g.percent, Some(0.0));
        assert_eq!(g.label, "Daily");
    }

    #[test]
    fn parses_codex_rate_limit_jsonl_line() {
        let line = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":37.5,"window_minutes":300,"resets_at":4600}}}}"#;
        let e = parse_codex_rate_limit_line(line).expect("rate limit");
        assert_eq!(e.percent, Some(37.5));
        assert_eq!(e.window_minutes, Some(300));
        assert_eq!(e.resets_at, Some(4600));
        assert_eq!(format_resets_at(4600, 1000).as_deref(), Some("1h 0m"));
    }
}
