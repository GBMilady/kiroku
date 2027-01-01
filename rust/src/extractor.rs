//! Rayon-parallelized deterministic 4-harness transcript extractor (Antigravity, Claude Code, OpenCode, Grok).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::config::ChronicleConfig;
use crate::models::RawTurn;
use crate::storage::{normalize_iso, parse_timestamp_utc, to_local_date};

fn user_req_lower_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<user_request>\s*(.*?)\s*</user_request>").expect("re"))
}

fn user_req_upper_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<USER_REQUEST>\s*(.*?)\s*</USER_REQUEST>").expect("re"))
}

fn user_query_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<user_query>\s*(.*?)\s*</user_query>").expect("re"))
}

fn strip_xml_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?s)<(?:t3_code_instructions|ADDITIONAL_METADATA|USER_SETTINGS_CHANGE|runtime_info|SYSTEM_MESSAGE|pull_request_linking|user_info|rules|system-reminder)>.*?</(?:t3_code_instructions|ADDITIONAL_METADATA|USER_SETTINGS_CHANGE|runtime_info|SYSTEM_MESSAGE|pull_request_linking|user_info|rules|system-reminder)>")
            .expect("re")
    })
}

fn data_uri_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"data:[a-zA-Z0-9.+_-]+/[a-zA-Z0-9.+_-]+;base64,[A-Za-z0-9+/=]{40,}")
            .expect("re")
    })
}

fn long_base64_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z0-9+/]{256,}={0,2}").expect("re"))
}

fn pem_private_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----",
            r"|-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----[\r\n]+[A-Za-z0-9+/=\s]{20,}",
        ))
        .expect("re")
    })
}

fn secret_token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"\b(?:sk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}",
            r"|sk_live_[A-Za-z0-9]{16,}",
            r"|rk_live_[A-Za-z0-9]{16,}",
            r"|sq_[A-Za-z0-9_-]{16,}",
            r"|gh[posu]_[A-Za-z0-9]{20,}",
            r"|github_pat_[A-Za-z0-9_]{20,}",
            r"|glpat-[A-Za-z0-9_-]{16,}",
            r"|hf_[A-Za-z0-9]{20,}",
            r"|xai-[A-Za-z0-9_-]{20,}",
            r"|AIza[0-9A-Za-z_-]{30,}",
            r"|AKIA[0-9A-Z]{16}",
            r"|xox[baprs]-[0-9A-Za-z-]{10,}",
            r"|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})\b",
            r"|(?i:Bearer\s+[A-Za-z0-9._-]{16,})",
            r"|(?i:Authorization:\s*Basic\s+[A-Za-z0-9+/=]{12,})",
            r"|(?i:aws_secret_access_key\s*[:=]\s*['\x22]?[A-Za-z0-9/+=]{32,}['\x22]?)",
            r"|(?i:KIROKU_(?:REMOTE|HTTP)_TOKEN\s*[:=]\s*['\x22]?[0-9a-fA-F]{32,}['\x22]?)",
            r"|(?:postgres(?:ql)?|mysql|mssql|mongodb(?:\+srv)?|rediss?|amqps?|https?)://[^\s:@/]*:[^\s@]+@",
        ))
        .expect("re")
    })
}

fn excess_nl_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").expect("re"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn strip_base64_and_noise(text: &str) -> String {
    let s = pem_private_key_re().replace_all(text, "[redacted-private-key]");
    let s = data_uri_re().replace_all(&s, "[inline-media-base64 omitted]");
    let s = secret_token_re().replace_all(&s, "[redacted-secret]");
    let s = long_base64_re().replace_all(&s, "[base64-blob omitted]");
    let s = s.replace("\r\n", "\n");
    let s = excess_nl_re().replace_all(&s, "\n\n");
    s.trim().to_string()
}

pub fn clean_user_content(raw: &str, max_handoff_chars: usize) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut text = raw.to_string();
    if let Some(cap) = user_query_re().captures(&text)
        && let Some(m) = cap.get(1)
    {
        text = m.as_str().to_string();
    }
    if let Some(cap) = user_req_lower_re().captures(&text)
        && let Some(m) = cap.get(1)
    {
        text = m.as_str().to_string();
    } else {
        text = strip_xml_re().replace_all(&text, "").into_owned();
        if let Some(cap) = user_req_upper_re().captures(&text)
            && let Some(m) = cap.get(1)
        {
            text = m.as_str().to_string();
        }
        text = strip_xml_re().replace_all(&text, "").into_owned();
    }
    let mut cleaned = strip_base64_and_noise(&text);
    if cleaned.starts_with("Context handoff (") && cleaned.chars().count() > max_handoff_chars {
        let orig_len = cleaned.chars().count();
        let cut: String = cleaned.chars().take(max_handoff_chars).collect();
        cleaned = format!(
            "{}\n\n[...context handoff truncated; original length={orig_len} chars]",
            cut.trim_end()
        );
    }
    cleaned.trim().to_string()
}

pub fn clean_assistant_content(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    strip_base64_and_noise(raw)
}

fn workspace_label_from_path(raw_path: &str) -> String {
    let decoded = percent_decode(raw_path.trim());
    let cleaned = decoded.strip_prefix("file://").unwrap_or(&decoded);
    if cleaned.is_empty() {
        return "unknown".to_string();
    }
    // Windows paths may appear in transcripts read on POSIX hosts, where
    // `Path::file_name` does not split on `\`; split on both separators so
    // `D:\\Proj` and `d:\\proj` label the same workspace (case is kept
    // for display and folded only when comparing/grouping).
    let is_windows = cleaned.contains('\\')
        || (cleaned.len() >= 2
            && cleaned.as_bytes()[0].is_ascii_alphabetic()
            && cleaned.as_bytes()[1] == b':');
    let name = if is_windows {
        cleaned
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or(cleaned)
            .to_string()
    } else {
        Path::new(cleaned)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(cleaned)
            .to_string()
    };
    if cleaned.contains(".t3/scratch/") || cleaned.contains(r".t3\scratch\") {
        format!("scratch/{name}")
    } else {
        name
    }
}

fn has_model_token(m: &str, token: &str) -> bool {
    m.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

pub fn infer_agent_from_model(model_name: Option<&str>, default: &str) -> String {
    let m = model_name.unwrap_or("").trim().to_lowercase();
    if m.is_empty() {
        return default.to_string();
    }
    // Gemini lineages (default rigs: neon, argon, hydrogen, helium, titanium, carbon, plus generic gemini)
    if has_model_token(&m, "neon") {
        "neon".to_string()
    } else if has_model_token(&m, "helium") {
        "helium".to_string()
    } else if has_model_token(&m, "carbon") {
        "carbon".to_string()
    } else if has_model_token(&m, "argon") {
        "argon".to_string()
    } else if has_model_token(&m, "hydrogen") {
        "hydrogen".to_string()
    } else if has_model_token(&m, "titanium") {
        "titanium".to_string()
    } else if m.contains("gemini") {
        "gemini".to_string()
    // Claude lineages
    } else if has_model_token(&m, "fable") {
        "fable".to_string()
    } else if has_model_token(&m, "mythos") {
        "mythos".to_string()
    } else if has_model_token(&m, "opus") {
        "opus".to_string()
    } else if has_model_token(&m, "sonnet") {
        "sonnet".to_string()
    } else if has_model_token(&m, "haiku") {
        "haiku".to_string()
    } else if m.contains("claude") {
        "claude".to_string()
    // OpenAI lineages (GPT-6 Astra / Sol / Terra / Luna + Codex + generic openai)
    } else if has_model_token(&m, "astra") {
        "astra".to_string()
    } else if has_model_token(&m, "sol") {
        "sol".to_string()
    } else if has_model_token(&m, "terra") {
        "terra".to_string()
    } else if has_model_token(&m, "luna") {
        "luna".to_string()
    } else if m.contains("codex") {
        "codex".to_string()
    } else if m.contains("gpt") || m.contains("openai") {
        "openai".to_string()
    // Other major families
    } else if m.contains("grok") {
        "grok".to_string()
    } else if m.contains("deepseek") {
        "deepseek".to_string()
    } else if m.contains("qwen") {
        "qwen".to_string()
    } else if has_model_token(&m, "glm") || m.contains("chatglm") || m.contains("zhipu") {
        "glm".to_string()
    } else if has_model_token(&m, "kimi") || m.contains("moonshot") {
        "kimi".to_string()
    } else if m.contains("mistral")
        || m.contains("devstral")
        || m.contains("codestral")
        || m.contains("mixtral")
        || m.contains("ministral")
    {
        "mistral".to_string()
    } else if m.contains("minimax") {
        "minimax".to_string()
    } else if has_model_token(&m, "gemma") {
        "gemma".to_string()
    } else if m.contains("nemotron") {
        "nemotron".to_string()
    } else if m.contains("cohere") || m.contains("command-r") || m.contains("command-a") {
        "cohere".to_string()
    } else if has_model_token(&m, "phi") {
        "phi".to_string()
    } else if m.contains("llama") {
        "llama".to_string()
    } else if m.contains("inkling") {
        "inkling".to_string()
    } else {
        default.to_string()
    }
}

/// Strip trailing reasoning/thinking-effort suffixes (e.g. `-high`, `-xhigh`, `-medium`,
/// `-low`, `-minimal`, `-max`, `-thinking`, `:thinking`) so effort presets are never treated
/// as distinct AI models during discovery or `[aliases]` resolution.
pub(crate) fn strip_thinking_effort_suffix(model: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "-xhigh",
        "-high",
        "-medium",
        "-med",
        "-low",
        "-minimal",
        "-max",
        "-thinking",
        ":thinking",
        "-reasoning",
        ":reasoning",
    ];
    let mut cur = model.trim();
    for _ in 0..2 {
        let lc = cur.to_ascii_lowercase();
        let mut stripped = false;
        for suf in SUFFIXES {
            if lc.ends_with(suf) && cur.len() > suf.len() {
                let candidate = cur[..cur.len() - suf.len()].trim_end_matches(['-', ':', ' ']);
                if candidate.chars().any(|c| c.is_ascii_alphanumeric()) {
                    cur = candidate;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    cur
}

pub fn resolve_extracted_agent(
    model_name: Option<&str>,
    default: &str,
    config: &ChronicleConfig,
) -> String {
    let m = model_name.unwrap_or("").trim().to_lowercase();
    if !m.is_empty() {
        // Exact full-model-string alias takes top priority (e.g. `my-custom-model-v2 = "luna"`),
        // falling back to the effort-stripped base model (e.g. `gemini-4-neon` for
        // `gemini-4-neon-high`), without allowing generic family aliases like `claude = "mythos"`
        // to hijack specific lineages like `claude-opus-5-5` before `infer_agent_from_model` runs!
        let base = strip_thinking_effort_suffix(&m);
        if let Some(target) = config.agent_aliases.get(&m).or_else(|| {
            (base != m)
                .then(|| config.agent_aliases.get(base))
                .flatten()
        }) && !target.is_empty()
        {
            return config.resolve_agent(Some(target));
        }
    }
    let inferred = infer_agent_from_model(model_name, default);
    config.resolve_agent(Some(&inferred))
}

fn classify_thread_kind(first_user_raw: Option<&str>, is_subagent: bool) -> &'static str {
    if is_subagent {
        return "subagent";
    }
    if let Some(u) = first_user_raw
        && (u.contains("Act as the implementation sub-agent")
            || u.contains("Act as the research sub-agent")
            || u.contains("[T3 Code: the agent in T3 thread"))
    {
        return "delegated";
    }
    "direct"
}

fn derive_title(fallback_id: &str, explicit: Option<&str>, first_user: Option<&str>) -> String {
    if let Some(e) = explicit {
        let t = e.trim();
        if !t.is_empty() {
            return t.lines().next().unwrap_or(t).chars().take(100).collect();
        }
    }
    if let Some(u) = first_user {
        let lines: Vec<&str> = u.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if let Some(chosen) = lines
            .iter()
            .copied()
            .find(|l| !l.starts_with("[T3 Code:"))
            .or_else(|| lines.first().copied())
        {
            let flat: String = chosen.split_whitespace().collect::<Vec<_>>().join(" ");
            let chars: Vec<char> = flat.chars().collect();
            if chars.len() > 84 {
                let s: String = chars[..81].iter().collect();
                return format!("{}...", s.trim_end());
            }
            if !flat.is_empty() {
                return flat;
            }
        }
    }
    format!("Thread {}", &fallback_id[..fallback_id.len().min(8)])
}

fn extract_text_blocks(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => {
            let mut parts = Vec::new();
            for blk in arr {
                if let Some(s) = blk.as_str() {
                    if !s.trim().is_empty() {
                        parts.push(s.to_string());
                    }
                } else if let Some(obj) = blk.as_object()
                    && matches!(
                        obj.get("type").and_then(Value::as_str),
                        // "text": Claude / grok / pi / generic; "input_text" /
                        // "output_text": OpenAI Responses-style blocks (Codex CLI).
                        Some("text" | "input_text" | "output_text")
                    )
                    && let Some(t) = obj.get("text").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    parts.push(t.to_string());
                }
            }
            parts.join("\n\n")
        }
        _ => String::new(),
    }
}

struct ConvMeta {
    title: String,
    workspace: String,
    is_subagent: bool,
}

fn load_ag_meta(db_path: &Path) -> HashMap<String, ConvMeta> {
    let mut map = HashMap::new();
    if !db_path.exists() {
        return map;
    }
    let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return map;
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT conversation_id, title, workspace_uris, parent_conversation_id, nesting_depth FROM conversation_summaries",
    ) else {
        return map;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            r.get::<_, Option<i64>>(4)?.unwrap_or(0),
        ))
    }) else {
        return map;
    };
    for row in rows.flatten() {
        let (cid, title, ws_raw, parent, depth) = row;
        let ws = if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&ws_raw)
            && let Some(first) = arr.first().and_then(Value::as_str)
        {
            workspace_label_from_path(first)
        } else if !ws_raw.is_empty() {
            workspace_label_from_path(&ws_raw)
        } else {
            "unknown".to_string()
        };
        map.insert(
            cid,
            ConvMeta {
                title: title.trim().to_string(),
                workspace: ws,
                is_subagent: depth > 0 || !parent.trim().is_empty(),
            },
        );
    }
    map
}

fn file_mtime_older_than_date(path: &Path, date_from: Option<&str>) -> bool {
    let Some(df) = date_from else {
        return false;
    };
    let Ok(nd) = chrono::NaiveDate::parse_from_str(df.trim(), "%Y-%m-%d") else {
        return false;
    };
    // Keep a generous 2-day buffer for local-vs-UTC timezone offsets and clock skew
    let cutoff = nd
        .checked_sub_days(chrono::Days::new(2))
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|dt| dt.and_utc().timestamp());
    let Some(cutoff_ts) = cutoff else {
        return false;
    };
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) else {
        return false;
    };
    (dur.as_secs() as i64) < cutoff_ts
}

pub fn extract_antigravity_transcripts(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let roots: Vec<PathBuf> = if config.antigravity_dirs.is_empty() {
        vec![config.antigravity_dir.clone()]
    } else {
        config.antigravity_dirs.clone()
    };

    let mut meta_map = HashMap::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut seen_cids: std::collections::HashSet<String> = std::collections::HashSet::new();

    for root in &roots {
        let sdb = root.join("conversation_summaries.db");
        for (k, v) in load_ag_meta(&sdb) {
            meta_map.entry(k).or_insert(v);
        }
        let brain = root.join("brain");
        if !brain.exists() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&brain) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let cid = entry.file_name().to_string_lossy().to_string();
                let logs = p.join(".system_generated").join("logs");
                let full = logs.join("transcript_full.jsonl");
                let compact = logs.join("transcript.jsonl");
                let chosen = if full.exists() {
                    Some(full)
                } else if compact.exists() {
                    Some(compact)
                } else {
                    None
                };
                if let Some(fp) = chosen
                    && !file_mtime_older_than_date(&fp, date_from)
                    && seen_cids.insert(cid.clone())
                {
                    files.push((cid, fp));
                }
            }
        }
    }

    let t3_titles = t3_native_title_map(&config.t3_userdata_dir);
    let mut turns: Vec<RawTurn> = files
        .par_iter()
        .flat_map(|(cid, fp)| {
            let meta = meta_map.get(cid);
            let is_sub = meta.map(|m| m.is_subagent).unwrap_or(false);
            if is_sub && !include_subagents {
                return Vec::new();
            }
            let t3_title = t3_titles
                .get(cid)
                .filter(|t| !is_boilerplate_thread_title(t))
                .cloned();
            let meta_title = meta
                .map(|m| m.title.as_str())
                .filter(|t| !is_boilerplate_thread_title(t))
                .map(str::to_string);
            let needs_title_fallback = t3_title.is_none() && meta_title.is_none();
            let title = t3_title
                .or(meta_title)
                .unwrap_or_else(|| format!("Thread {}", &cid[..cid.len().min(8)]));
            let workspace = meta
                .map(|m| m.workspace.clone())
                .unwrap_or_else(|| "unknown".to_string());
            let mut thread_kind = if is_sub { "subagent" } else { "direct" };
            let mut saw_first_user = false;
            let mut model_counts: HashMap<String, usize> = HashMap::new();
            let mut local_turns = Vec::new();

            let Ok(fh) = File::open(fp) else {
                return Vec::new();
            };
            for line in BufReader::new(fh).lines().map_while(Result::ok) {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(obj) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                let rec_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if let Some(m) = obj.get("model").and_then(Value::as_str)
                    && !m.trim().is_empty()
                {
                    *model_counts.entry(m.trim().to_string()).or_insert(0) += 1;
                }
                let (role, cleaned) = match rec_type {
                    "USER_INPUT" => {
                        let raw_u = obj.get("content").and_then(Value::as_str).unwrap_or("");
                        if !saw_first_user {
                            saw_first_user = true;
                            thread_kind = classify_thread_kind(Some(raw_u), is_sub);
                        }
                        ("user", clean_user_content(raw_u, 1600))
                    }
                    "PLANNER_RESPONSE" => {
                        let Some(raw_c) = obj.get("content").and_then(Value::as_str) else {
                            continue;
                        };
                        if raw_c.trim().is_empty() {
                            continue;
                        }
                        ("assistant", clean_assistant_content(raw_c))
                    }
                    _ => continue,
                };
                if cleaned.is_empty() {
                    continue;
                }
                let Some(created_at) = obj.get("created_at").and_then(Value::as_str) else {
                    continue;
                };
                let Ok(dt_utc) = parse_timestamp_utc(created_at) else {
                    continue;
                };
                let utc_iso = dt_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                let local_date = to_local_date(&utc_iso, &config.timezone_name);
                if let Some(df) = date_from
                    && local_date.as_str() < df
                {
                    continue;
                }
                if let Some(dt) = date_to
                    && local_date.as_str() > dt
                {
                    continue;
                }
                let step_index = obj.get("step_index").and_then(Value::as_i64).unwrap_or(0);
                let model_name = obj
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let author =
                    resolve_extracted_agent(Some(&model_name), &config.default_agent_id, config);
                let char_count = cleaned.chars().count();
                local_turns.push(RawTurn {
                    id: format!("{cid}:{step_index}"),
                    conversation_id: cid.clone(),
                    step_index,
                    role: role.to_string(),
                    occurred_at: utc_iso,
                    local_date,
                    thread_title: title.clone(),
                    workspace: workspace.clone(),
                    content: cleaned,
                    author_agent: author,
                    model_name,
                    thread_kind: thread_kind.to_string(),
                    is_subagent: is_sub,
                    char_count,
                });
            }
            // Inherit model/lineage for empty-model turns (e.g. Antigravity USER_INPUT rows) from the
            // next/nearest non-empty PLANNER_RESPONSE model in the same conversation, falling back to
            // the conversation's dominant model across the whole transcript so non-default-lineage
            // sessions never split across two authors.
            let dominant_model = model_counts
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
                .map(|(m, _)| m)
                .unwrap_or_default();
            let n = local_turns.len();
            for i in 0..n {
                if !local_turns[i].model_name.is_empty() {
                    continue;
                }
                let next_m = ((i + 1)..n).find_map(|j| {
                    let m = &local_turns[j].model_name;
                    if m.is_empty() { None } else { Some(m.clone()) }
                });
                let prev_m = (0..i).rev().find_map(|j| {
                    let m = &local_turns[j].model_name;
                    if m.is_empty() { None } else { Some(m.clone()) }
                });
                let inherited = next_m.or(prev_m).unwrap_or_else(|| dominant_model.clone());
                if !inherited.is_empty() {
                    local_turns[i].author_agent =
                        resolve_extracted_agent(Some(&inherited), &config.default_agent_id, config);
                    local_turns[i].model_name = inherited;
                }
            }
            if needs_title_fallback
                && let Some(derived) = local_turns
                    .iter()
                    .find(|t| t.role == "user" && !t.content.trim().is_empty())
                    .and_then(|t| synthesize_fallback_thread_title(&t.content))
            {
                for t in &mut local_turns {
                    t.thread_title = derived.clone();
                }
            }
            local_turns
        })
        .collect();

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

pub fn extract_claude_transcripts(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let root = &config.claude_projects_dir;
    if !root.exists() {
        return Vec::new();
    }
    let mut files = Vec::new();
    if let Ok(proj_dirs) = fs::read_dir(root) {
        for pdir in proj_dirs.flatten() {
            let pp = pdir.path();
            if !pp.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&pp) {
                for entry in entries.flatten() {
                    let fp = entry.path();
                    if fp.is_file()
                        && fp.extension().and_then(|e| e.to_str()) == Some("jsonl")
                        && !file_mtime_older_than_date(&fp, date_from)
                    {
                        files.push(fp);
                    }
                }
            }
        }
    }

    let mut turns: Vec<RawTurn> = files
        .par_iter()
        .flat_map(|fp| {
            let session_id = fp
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let cid = format!("cc:{session_id}");
            let mut explicit_title = String::new();
            let mut cwd = String::new();
            let mut model_counts: HashMap<String, usize> = HashMap::new();
            let mut raw_records: Vec<(i64, &'static str, String, String, String)> = Vec::new();
            let mut first_user_raw: Option<String> = None;
            let mut first_user_clean: Option<String> = None;
            let mut step_idx: i64 = 0;

            let Ok(fh) = File::open(fp) else {
                return Vec::new();
            };
            for line in BufReader::new(fh).lines().map_while(Result::ok) {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(obj) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                let rtype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if rtype == "summary" {
                    if let Some(s) = obj.get("summary").and_then(Value::as_str) {
                        explicit_title = s.trim().to_string();
                    }
                    continue;
                }
                if obj
                    .get("isSidechain")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    && !include_subagents
                {
                    continue;
                }
                if obj.get("isMeta").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                if cwd.is_empty()
                    && let Some(c) = obj.get("cwd").and_then(Value::as_str)
                {
                    cwd = c.to_string();
                }
                if rtype != "user" && rtype != "assistant" {
                    continue;
                }
                let Some(msg) = obj.get("message").and_then(Value::as_object) else {
                    continue;
                };
                let Some(ts) = obj.get("timestamp").and_then(Value::as_str) else {
                    continue;
                };
                let Ok(dt_utc) = parse_timestamp_utc(ts) else {
                    continue;
                };
                let utc_iso = dt_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                let raw_text = extract_text_blocks(msg.get("content"));
                if raw_text.trim().is_empty() {
                    continue;
                }

                if rtype == "user" {
                    if first_user_raw.is_none() {
                        first_user_raw = Some(raw_text.clone());
                    }
                    let cleaned = clean_user_content(&raw_text, 1600);
                    if cleaned.is_empty() {
                        continue;
                    }
                    if first_user_clean.is_none() {
                        first_user_clean = Some(cleaned.clone());
                    }
                    raw_records.push((step_idx, "user", cleaned, utc_iso, String::new()));
                } else {
                    let model_name = msg
                        .get("model")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if model_name == "<synthetic>" {
                        continue;
                    }
                    if !model_name.is_empty() {
                        *model_counts.entry(model_name.clone()).or_insert(0) += 1;
                    }
                    let cleaned = clean_assistant_content(&raw_text);
                    if cleaned.is_empty() {
                        continue;
                    }
                    raw_records.push((step_idx, "assistant", cleaned, utc_iso, model_name));
                }
                step_idx += 1;
            }

            if raw_records.is_empty() || model_counts.is_empty() {
                return Vec::new();
            }
            let dominant_model = model_counts
                .into_iter()
                .max_by_key(|(_, c)| *c)
                .map(|(m, _)| m)
                .unwrap_or_default();
            let session_agent = resolve_extracted_agent(Some(&dominant_model), "claude", config);
            let thread_kind = classify_thread_kind(first_user_raw.as_deref(), false);
            let title = derive_title(
                &session_id,
                if explicit_title.is_empty() {
                    None
                } else {
                    Some(&explicit_title)
                },
                first_user_clean.as_deref(),
            );
            let workspace = workspace_label_from_path(&cwd);

            let mut out = Vec::new();
            for (s_idx, role, cleaned, utc_iso, model_name) in raw_records {
                let local_date = to_local_date(&utc_iso, &config.timezone_name);
                if let Some(df) = date_from
                    && local_date.as_str() < df
                {
                    continue;
                }
                if let Some(dt) = date_to
                    && local_date.as_str() > dt
                {
                    continue;
                }
                let m_eff = if model_name.is_empty() {
                    dominant_model.clone()
                } else {
                    model_name
                };
                let author = resolve_extracted_agent(Some(&m_eff), &session_agent, config);
                let char_count = cleaned.chars().count();
                out.push(RawTurn {
                    id: format!("{cid}:{s_idx}"),
                    conversation_id: cid.clone(),
                    step_index: s_idx,
                    role: role.to_string(),
                    occurred_at: utc_iso,
                    local_date,
                    thread_title: title.clone(),
                    workspace: workspace.clone(),
                    content: cleaned,
                    author_agent: author,
                    model_name: m_eff,
                    thread_kind: thread_kind.to_string(),
                    is_subagent: false,
                    char_count,
                });
            }
            out
        })
        .collect();

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

pub fn extract_opencode_transcripts(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let db_path = &config.opencode_db_path;
    if !db_path.exists() {
        return Vec::new();
    }
    let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let mut parts_by_msg: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT message_id, data FROM session_part WHERE type = 'text' ORDER BY message_id ASC, ordinal ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))) {
            for (mid, data_s) in rows.flatten() {
                if let Ok(v) = serde_json::from_str::<Value>(&data_s)
                    && let Some(t) = v.get("text").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    parts_by_msg.entry(mid).or_default().push(t.to_string());
                }
            }
        }
    }

    let mut msgs_by_sess: HashMap<String, Vec<(String, String, i64, i64, String)>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, session_id, type, seq, time_created, data FROM session_message WHERE type IN ('user', 'assistant') ORDER BY session_id ASC, seq ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3).unwrap_or(0),
                r.get::<_, i64>(4).unwrap_or(0),
                r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            ))
        }) {
            for (mid, sid, mtype, seq, tc, data_s) in rows.flatten() {
                msgs_by_sess.entry(sid).or_default().push((mid, mtype, seq, tc, data_s));
            }
        }
    }

    let mut turns = Vec::new();
    let Ok(mut s_stmt) = conn.prepare(
        "SELECT id, parent_id, directory, title, model, time_created FROM session_v2 ORDER BY time_created ASC",
    ) else {
        return Vec::new();
    };
    let Ok(s_rows) = s_stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, i64>(5).unwrap_or(0),
        ))
    }) else {
        return Vec::new();
    };

    for (sid, parent_id, dir, title_opt, model_opt, s_tc) in s_rows.flatten() {
        let is_sub = parent_id.as_deref().map(|s| !s.is_empty()).unwrap_or(false);
        if is_sub && !include_subagents {
            continue;
        }
        let Some(s_msgs) = msgs_by_sess.get(&sid) else {
            continue;
        };
        let mut model_name = String::new();
        if let Some(ms) = model_opt {
            if let Ok(v) = serde_json::from_str::<Value>(&ms) {
                let prov = v
                    .get("providerID")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let mid = v.get("id").and_then(Value::as_str).unwrap_or("").trim();
                model_name = if !prov.is_empty() && !mid.is_empty() {
                    format!("{prov}/{mid}")
                } else if !mid.is_empty() {
                    mid.to_string()
                } else {
                    prov.to_string()
                };
            } else {
                model_name = ms;
            }
        }
        let author = resolve_extracted_agent(Some(&model_name), "opencode", config);
        let workspace = workspace_label_from_path(&dir);
        let cid = format!("oc:{sid}");

        let mut first_user_raw: Option<String> = None;
        let mut first_user_clean: Option<String> = None;
        let mut session_turns: Vec<(i64, String, String, String)> = Vec::new();
        let mut has_assistant = false;

        for (mid, mtype, seq, tc, data_s) in s_msgs {
            let ms = if *tc > 0 { *tc } else { s_tc };
            let secs = ms / 1000;
            let nsecs = ((ms % 1000).max(0) as u32) * 1_000_000;
            let dt = DateTime::<Utc>::from_timestamp(secs, nsecs).unwrap_or_else(Utc::now);
            let utc_iso = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();

            if mtype == "user" {
                let raw_u = serde_json::from_str::<Value>(data_s)
                    .ok()
                    .and_then(|v| v.get("text").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                if first_user_raw.is_none() {
                    first_user_raw = Some(raw_u.clone());
                }
                let cleaned = clean_user_content(&raw_u, 1600);
                if cleaned.is_empty() {
                    continue;
                }
                if first_user_clean.is_none() {
                    first_user_clean = Some(cleaned.clone());
                }
                session_turns.push((*seq, "user".to_string(), cleaned, utc_iso));
            } else {
                let raw_a = parts_by_msg
                    .get(mid)
                    .map(|p| p.join("\n\n"))
                    .unwrap_or_default();
                let cleaned = clean_assistant_content(&raw_a);
                if cleaned.is_empty() {
                    continue;
                }
                has_assistant = true;
                session_turns.push((*seq, "assistant".to_string(), cleaned, utc_iso));
            }
        }

        if !has_assistant {
            continue;
        }
        let title = derive_title(&sid, title_opt.as_deref(), first_user_clean.as_deref());
        let thread_kind = classify_thread_kind(first_user_raw.as_deref(), is_sub);
        let m_eff = if model_name.is_empty() {
            "opencode".to_string()
        } else {
            model_name
        };

        for (seq, role, cleaned, utc_iso) in session_turns {
            let local_date = to_local_date(&utc_iso, &config.timezone_name);
            if let Some(df) = date_from
                && local_date.as_str() < df
            {
                continue;
            }
            if let Some(dt) = date_to
                && local_date.as_str() > dt
            {
                continue;
            }
            let char_count = cleaned.chars().count();
            turns.push(RawTurn {
                id: format!("{cid}:{seq}"),
                conversation_id: cid.clone(),
                step_index: seq,
                role,
                occurred_at: utc_iso,
                local_date,
                thread_title: title.clone(),
                workspace: workspace.clone(),
                content: cleaned,
                author_agent: author.clone(),
                model_name: m_eff.clone(),
                thread_kind: thread_kind.to_string(),
                is_subagent: is_sub,
                char_count,
            });
        }
    }

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

/// Extract user/assistant dialogue turns from Berserker's SQLite session store
/// (`~/.local/share/berserker/sessions.db`, opened strictly read-only).
pub fn extract_berserker_transcripts(
    config: &ChronicleConfig,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let db_path = &config.berserker_db_path;
    if !db_path.is_file() {
        return Vec::new();
    }
    let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };

    let mut msgs_by_sess: HashMap<String, Vec<(i64, String, String)>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT session_id, seq, role, json FROM messages WHERE role IN ('user', 'assistant') ORDER BY session_id ASC, seq ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1).unwrap_or(0),
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        }) {
            for (sid, seq, role, json_s) in rows.flatten() {
                msgs_by_sess.entry(sid).or_default().push((seq, role, json_s));
            }
        }
    }

    let Ok(mut s_stmt) = conn.prepare(
        "SELECT id, task, model, profile, created, updated FROM sessions ORDER BY created ASC",
    ) else {
        return Vec::new();
    };
    let Ok(s_rows) = s_stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            r.get::<_, Option<String>>(5)?.unwrap_or_default(),
        ))
    }) else {
        return Vec::new();
    };

    let extract_msg_text = |json_s: &str| -> String {
        let Ok(v) = serde_json::from_str::<Value>(json_s) else {
            return String::new();
        };
        match v.get("content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|it| it.get("text").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        }
    };

    let mut turns = Vec::new();
    for (sid, task, model, profile, created, updated) in s_rows.flatten() {
        let Some(s_msgs) = msgs_by_sess.get(&sid) else {
            continue;
        };
        let ts_raw = if !created.trim().is_empty() {
            created.trim()
        } else {
            updated.trim()
        };
        let dt = DateTime::parse_from_rfc3339(ts_raw)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let utc_iso = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let local_date = to_local_date(&utc_iso, &config.timezone_name);
        if let Some(df) = date_from
            && local_date.as_str() < df
        {
            continue;
        }
        if let Some(dt_to) = date_to
            && local_date.as_str() > dt_to
        {
            continue;
        }

        let model_trimmed = model.trim();
        let profile_trimmed = profile.trim();
        let default_lineage = if !profile_trimmed.is_empty() {
            profile_trimmed
        } else {
            "berserker"
        };
        let author = resolve_extracted_agent(
            (!model_trimmed.is_empty() && !model_trimmed.eq_ignore_ascii_case("auto"))
                .then_some(model_trimmed),
            default_lineage,
            config,
        );
        let m_eff = if !model_trimmed.is_empty() {
            model_trimmed.to_string()
        } else {
            default_lineage.to_string()
        };
        let cid = format!("bsk:{sid}");

        let mut first_user_raw: Option<String> = None;
        let mut first_user_clean: Option<String> = None;
        let mut session_turns: Vec<(i64, String, String)> = Vec::new();
        let mut has_assistant = false;

        for (seq, role, json_s) in s_msgs {
            let raw_text = extract_msg_text(json_s);
            if role == "user" {
                if first_user_raw.is_none() {
                    first_user_raw = Some(raw_text.clone());
                }
                let cleaned = clean_user_content(&raw_text, 1600);
                if cleaned.is_empty() {
                    continue;
                }
                if first_user_clean.is_none() {
                    first_user_clean = Some(cleaned.clone());
                }
                session_turns.push((*seq, "user".to_string(), cleaned));
            } else {
                let cleaned = clean_assistant_content(&raw_text);
                if cleaned.is_empty() {
                    continue;
                }
                has_assistant = true;
                session_turns.push((*seq, "assistant".to_string(), cleaned));
            }
        }

        if !has_assistant {
            continue;
        }

        let title_opt = (!task.trim().is_empty()).then_some(task.trim());
        let title = derive_title(&sid, title_opt, first_user_clean.as_deref());
        let thread_kind = classify_thread_kind(first_user_raw.as_deref(), false);

        for (seq, role, cleaned) in session_turns {
            let char_count = cleaned.chars().count();
            turns.push(RawTurn {
                id: format!("{cid}:{seq}"),
                conversation_id: cid.clone(),
                step_index: seq,
                role,
                occurred_at: utc_iso.clone(),
                local_date: local_date.clone(),
                thread_title: title.clone(),
                workspace: "berserker".to_string(),
                content: cleaned,
                author_agent: author.clone(),
                model_name: m_eff.clone(),
                thread_kind: thread_kind.to_string(),
                is_subagent: false,
                char_count,
            });
        }
    }

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

/// Return true when `table` has a column named `col` (lets optional Hermes columns degrade gracefully).
fn sqlite_has_column(conn: &Connection, table: &str, col: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return false;
    };
    rows.flatten().any(|c| c.eq_ignore_ascii_case(col))
}

/// Hermes `messages.timestamp` / `sessions.started_at` as UTC: unix seconds (REAL), unix ms, or ISO text.
fn hermes_timestamp_utc(v: &rusqlite::types::Value) -> Option<DateTime<Utc>> {
    use rusqlite::types::Value as SqlValue;
    let from_secs = |s: f64| {
        let s = if s > 1.0e12 { s / 1000.0 } else { s };
        if s <= 0.0 {
            return None;
        }
        let secs = s.trunc() as i64;
        let nsecs = ((s.fract() * 1.0e9) as u32).min(999_999_999);
        DateTime::<Utc>::from_timestamp(secs, nsecs)
    };
    match v {
        SqlValue::Integer(i) => from_secs(*i as f64),
        SqlValue::Real(f) => from_secs(*f),
        SqlValue::Text(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(from_secs)
            .or_else(|| parse_timestamp_utc(s).ok()),
        _ => None,
    }
}

/// Extract only the human-readable text of a Hermes `messages.content` cell, which is either plain
/// text or a JSON array of typed content parts (`{"type":"text","text":...}`); image parts are dropped.
fn hermes_content_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') {
        return raw.to_string();
    }
    // Only treat it as content parts when it really looks like them (a JSON array of typed parts);
    // a user who pasted a literal JSON array keeps their text verbatim.
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(trimmed) else {
        return raw.to_string();
    };
    if parts.is_empty()
        || !parts
            .iter()
            .all(|p| p.get("type").and_then(Value::as_str).is_some())
    {
        return raw.to_string();
    }
    parts
        .iter()
        .filter(|p| {
            matches!(
                p.get("type").and_then(Value::as_str),
                Some("text" | "input_text" | "output_text")
            )
        })
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .filter(|t| !t.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Extract Hermes Agent conversations from `[paths] hermes_state_db` (default `$HERMES_HOME/state.db`
/// or `~/.hermes/state.db`) and any explicitly opted-in `[paths] hermes_profiles`.
///
/// Opens ONLY `state.db`, read-only (the same directory holds `.env` / `auth.json` secrets).
/// Keeps `user` / `assistant` text content only (no tool rows, `tool_calls`, `reasoning`, or
/// `_compressed_summary`), skips inactive/compacted rows, archived/hidden sessions, and
/// `source = "kiroku_sleep"` headless consolidation runs (even under `["*"]`), and only
/// ingests sessions whose `source` is in `[paths] hermes_sources` (default: local interactive
/// sources, see `default_hermes_sources`) so cron/photon/tool runs and bridged messaging-platform
/// chats stay out unless explicitly opted in. Compression continuations (`parent_session_id`) share
/// the root session's thread; `source = "subagent"` sessions are subagent threads.
/// Named profiles use `hermes:{profile}:{root_sid}` conversation IDs to prevent cross-profile
/// collisions and never auto-glob `~/.hermes/profiles/*`.
pub fn extract_hermes_transcripts(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    if config.hermes_sources.is_empty() {
        return Vec::new();
    }
    let mut seen_dbs: HashSet<PathBuf> = HashSet::new();
    let mut all_turns: Vec<RawTurn> = Vec::new();

    if config.hermes_state_db.is_file() {
        let canon = fs::canonicalize(&config.hermes_state_db)
            .unwrap_or_else(|_| config.hermes_state_db.clone());
        if seen_dbs.insert(canon) {
            all_turns.extend(extract_hermes_db(
                &config.hermes_state_db,
                None,
                config,
                include_subagents,
                date_from,
                date_to,
            ));
        }
    }

    for profile in &config.hermes_profiles {
        if profile.eq_ignore_ascii_case("default") {
            continue;
        }
        let Some(prof_dir) = config.hermes_profile_dir(profile) else {
            continue;
        };
        let prof_db = prof_dir.join("state.db");
        if !prof_db.is_file() {
            continue;
        }
        let canon = fs::canonicalize(&prof_db).unwrap_or_else(|_| prof_db.clone());
        if !seen_dbs.insert(canon) {
            continue;
        }
        all_turns.extend(extract_hermes_db(
            &prof_db,
            Some(profile.as_str()),
            config,
            include_subagents,
            date_from,
            date_to,
        ));
    }

    all_turns
}

fn extract_hermes_db(
    db_path: &Path,
    profile_ns: Option<&str>,
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let Ok(conn) = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));

    let allow_all = config.hermes_sources.iter().any(|s| s == "*");
    let source_allowed = |src: &str| {
        let trimmed = src.trim();
        // Always exclude Kiroku's own headless sleep consolidation runs to prevent recursive feedback.
        if trimmed.eq_ignore_ascii_case("kiroku_sleep") {
            return false;
        }
        allow_all
            || config
                .hermes_sources
                .iter()
                .any(|a| a.eq_ignore_ascii_case(trimmed))
    };

    // Optional columns differ across Hermes versions; only filter on the ones that exist.
    let col = |t: &str, c: &str| sqlite_has_column(&conn, t, c);
    let opt_col = |t: &str, c: &str| {
        if col(t, c) {
            c.to_string()
        } else {
            "NULL".to_string()
        }
    };

    struct HermesSession {
        source: String,
        parent: Option<String>,
        title: Option<String>,
        model: String,
        workspace: String,
        started_at: Option<DateTime<Utc>>,
        eligible: bool,
    }
    // Load every session (not just eligible ones) so compression chains can be walked to their root
    // even when an ancestor is archived or from a source that is not allowlisted.
    // Note: Hermes marks persistent rooms like `Bot Chat` (`source = 'local'`) with `hidden = 1,
    // archived = 0` solely to keep them out of the CLI sidebar — never treat `hidden` as deleted!
    // Unwanted internal sources (`bot_room`, `cron`, `photon`, `tool`, `kiroku_sleep`, ...) are
    // already filtered by `source_allowed(&source)`.
    let s_sql = format!(
        "SELECT id, COALESCE(source, ''), {}, {}, COALESCE(model, ''), {}, {}, {}, {} FROM sessions",
        opt_col("sessions", "parent_session_id"),
        opt_col("sessions", "title"),
        opt_col("sessions", "git_repo_root"),
        opt_col("sessions", "cwd"),
        opt_col("sessions", "started_at"),
        opt_col("sessions", "archived"),
    );
    let mut sessions: HashMap<String, HermesSession> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(&s_sql)
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2).unwrap_or(None),
                r.get::<_, Option<String>>(3).unwrap_or(None),
                r.get::<_, String>(4).unwrap_or_default(),
                r.get::<_, Option<String>>(5).unwrap_or(None),
                r.get::<_, Option<String>>(6).unwrap_or(None),
                r.get::<_, rusqlite::types::Value>(7)?,
                r.get::<_, Option<i64>>(8).unwrap_or(None).unwrap_or(0) != 0,
            ))
        })
    {
        for (sid, source, parent, title, model, repo_root, cwd, started, is_archived) in
            rows.flatten()
        {
            let eligible = !is_archived && source_allowed(&source);
            let ws_path = repo_root
                .filter(|s| !s.trim().is_empty())
                .or(cwd)
                .unwrap_or_default();
            sessions.insert(
                sid,
                HermesSession {
                    source: source.trim().to_lowercase(),
                    parent: parent.filter(|p| !p.trim().is_empty()),
                    title,
                    model,
                    workspace: workspace_label_from_path(&ws_path),
                    started_at: hermes_timestamp_utc(&started),
                    eligible,
                },
            );
        }
    }
    if !sessions.values().any(|s| s.eligible) {
        return Vec::new();
    }

    // `parent_session_id` is NOT a subagent marker: Hermes sets it when context compression (and the
    // TUI/relay paths) continue a conversation in a fresh child session. Walk each chain to its root
    // (cycle guard + depth cap) so a compressed conversation stays one Kiroku thread.
    let root_of = |sid: &str| -> String {
        let mut cur = sid.to_string();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for _ in 0..64 {
            if !seen.insert(cur.clone()) {
                break;
            }
            match sessions.get(&cur).and_then(|s| s.parent.as_ref()) {
                Some(p) if sessions.contains_key(p) => cur = p.clone(),
                _ => break,
            }
        }
        cur
    };

    // Fast pushdown on timestamp when date_from is provided (with 1-day UTC safety margin). Numeric
    // comparison is conservative: ms or ISO-text timestamps always pass and are re-filtered below.
    let since_secs: Option<f64> = date_from.and_then(|df| {
        chrono::NaiveDate::parse_from_str(df.trim(), "%Y-%m-%d")
            .ok()
            .and_then(|d| d.checked_sub_days(chrono::Days::new(1)))
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| d.and_utc().timestamp() as f64)
    });
    // Match Hermes's `TranscriptView.DISPLAY` semantics: preserve real auto-compressed historical
    // turns (`active = 0, compacted = 1`) alongside live tail turns (`active = 1, compacted = 0`),
    // while still excluding rolled-back/edited inactive rows (`active = 0, compacted = 0`) and
    // synthetic compressor summary rows (`_compressed_summary = 1` or non-empty text).
    let has_active = col("messages", "active");
    let has_compacted = col("messages", "compacted");
    let has_compressed_summary = col("messages", "_compressed_summary");
    let has_msg_uid = col("messages", "message_uid");
    let mut m_where: Vec<String> = vec![
        "role IN ('user', 'assistant')".to_string(),
        "content IS NOT NULL".to_string(),
    ];
    if has_active && has_compacted {
        m_where.push("(COALESCE(active, 1) != 0 OR COALESCE(compacted, 0) != 0)".to_string());
    } else if has_active {
        m_where.push("COALESCE(active, 1) != 0".to_string());
    }
    if has_compressed_summary {
        m_where.push(
            "(_compressed_summary IS NULL OR _compressed_summary = 0 OR _compressed_summary = '')"
                .to_string(),
        );
    }
    if let Some(since) = since_secs {
        m_where.push(format!("(timestamp IS NULL OR timestamp >= {since})"));
    }
    let uid_select = if has_msg_uid { "message_uid" } else { "NULL" };
    let m_sql = format!(
        "SELECT rowid, session_id, role, content, timestamp, {uid_select} FROM messages WHERE {} ORDER BY session_id ASC, rowid ASC",
        m_where.join(" AND ")
    );
    let mut msgs_by_sess: HashMap<String, Vec<(i64, String, String, rusqlite::types::Value)>> =
        HashMap::new();
    let mut seen_uids_by_sess: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(&m_sql)
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3).unwrap_or_default(),
                r.get::<_, rusqlite::types::Value>(4)?,
                r.get::<_, Option<String>>(5).unwrap_or(None),
            ))
        })
    {
        for (rowid, sid, role, content, ts, msg_uid) in rows.flatten() {
            if sessions.get(&sid).is_some_and(|s| s.eligible) {
                if let Some(uid) = msg_uid.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                    let seen = seen_uids_by_sess.entry(sid.clone()).or_default();
                    if !seen.insert(uid.to_string()) {
                        continue;
                    }
                }
                msgs_by_sess
                    .entry(sid)
                    .or_default()
                    .push((rowid, role, content, ts));
            }
        }
    }

    // Precompute each compression root's earliest cleaned user message so untitled continuation
    // sessions share their root session's derived `thread_title` under `hermes:{root_sid}`, AND
    // mark any session/root whose opening user turn is a Kiroku unattended sleep prompt so
    // gateway-backed `--oneshot` (`source = 'oneshot'` or `'cli'`) sleep runs are excluded even
    // when `extract_hermes_transcripts()` is called directly (never dropping ordinary chats that
    // merely quote sleep headers on turn 2+).
    // Tuple: (from_root_session, rowid, cleaned_user_text).
    let mut root_first_user: HashMap<String, (bool, i64, String)> = HashMap::new();
    let mut sleep_session_ids: HashSet<String> = HashSet::new();
    for (sid, s_msgs) in &msgs_by_sess {
        let Some(sess) = sessions.get(sid) else {
            continue;
        };
        let is_sub = sess.source == "subagent";
        let root_sid = if is_sub { sid.clone() } else { root_of(sid) };
        let is_root = *sid == root_sid;
        for (rowid, role, content, _) in s_msgs {
            if role != "user" {
                continue;
            }
            let text = hermes_content_text(content);
            let cleaned = clean_user_content(&text, 1600);
            if cleaned.is_empty() {
                continue;
            }
            if (is_root || is_sub)
                && (is_sleep_consolidation_prompt(&text) || is_sleep_consolidation_prompt(&cleaned))
            {
                sleep_session_ids.insert(sid.clone());
            }
            if !is_sub {
                let replace = match root_first_user.get(&root_sid) {
                    None => true,
                    Some((prev_root, prev_rowid, _)) => {
                        (is_root && !*prev_root) || (is_root == *prev_root && *rowid < *prev_rowid)
                    }
                };
                if replace {
                    root_first_user.insert(root_sid.clone(), (is_root, *rowid, cleaned));
                }
            }
            break;
        }
    }

    // Also check the opening user turn of any compression root that fell outside `date_from` so
    // continuation sessions of a sleep consolidation run are still excluded reliably.
    let mut unseen_roots: HashSet<String> = HashSet::new();
    for sid in msgs_by_sess.keys() {
        if let Some(sess) = sessions.get(sid)
            && sess.source != "subagent"
        {
            let root_sid = root_of(sid);
            if !msgs_by_sess.contains_key(&root_sid) && !sleep_session_ids.contains(&root_sid) {
                unseen_roots.insert(root_sid);
            }
        }
    }
    if !unseen_roots.is_empty()
        && let Ok(mut root_stmt) = conn.prepare(
            "SELECT content FROM messages WHERE session_id = ?1 AND role = 'user' AND content IS NOT NULL ORDER BY rowid ASC LIMIT 1",
        )
    {
        for root_sid in unseen_roots {
            if let Ok(content) = root_stmt.query_row(rusqlite::params![&root_sid], |r| {
                r.get::<_, String>(0)
            }) {
                let text = hermes_content_text(&content);
                let cleaned = clean_user_content(&text, 1600);
                if is_sleep_consolidation_prompt(&text) || is_sleep_consolidation_prompt(&cleaned) {
                    sleep_session_ids.insert(root_sid);
                }
            }
        }
    }

    let mut turns = Vec::new();
    for (sid, s_msgs) in msgs_by_sess {
        let Some(sess) = sessions.get(&sid) else {
            continue;
        };
        // Hermes marks delegated subagent runs with `source = "subagent"`.
        let is_sub = sess.source == "subagent";
        if is_sub && !include_subagents {
            continue;
        }
        // Subagent runs stay their own thread; everything else joins its compression chain's root.
        let root_sid = if is_sub { sid.clone() } else { root_of(&sid) };
        if sleep_session_ids.contains(&sid) || (!is_sub && sleep_session_ids.contains(&root_sid)) {
            continue;
        }
        // Opted-in named Hermes profiles (`[paths] hermes_profiles`) represent distinct
        // persona/agent instances (own SOUL.md, memory, and state.db): bind their turns to
        // the profile lineage directly (honoring `[aliases]` on the profile name) so they
        // never bleed out when switching models and never require global family catch-alls
        // like `deepseek = "leona"` that hijack other harnesses.
        let author = match profile_ns {
            Some(p) if !p.trim().is_empty() => config.resolve_agent(Some(p)),
            _ => resolve_extracted_agent(Some(&sess.model), "hermes", config),
        };
        let root = sessions.get(&root_sid).unwrap_or(sess);
        let cid = match profile_ns {
            Some(p) => format!("hermes:{p}:{root_sid}"),
            None => format!("hermes:{root_sid}"),
        };
        let workspace = if sess.workspace == "unknown" {
            root.workspace.clone()
        } else {
            sess.workspace.clone()
        };

        let mut first_user_raw: Option<String> = None;
        let mut first_user_clean: Option<String> = None;
        let mut session_turns: Vec<(i64, String, String, String)> = Vec::new();
        for (rowid, role, content, ts) in s_msgs {
            let Some(dt) = hermes_timestamp_utc(&ts).or(sess.started_at) else {
                continue;
            };
            let utc_iso = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
            let text = hermes_content_text(&content);
            if role == "user" {
                if first_user_raw.is_none() {
                    first_user_raw = Some(text.clone());
                }
                let cleaned = clean_user_content(&text, 1600);
                if cleaned.is_empty() {
                    continue;
                }
                if first_user_clean.is_none() {
                    first_user_clean = Some(cleaned.clone());
                }
                session_turns.push((rowid, role, cleaned, utc_iso));
            } else {
                let cleaned = clean_assistant_content(&text);
                if cleaned.trim().is_empty() {
                    continue;
                }
                session_turns.push((rowid, role, cleaned, utc_iso));
            }
        }
        if session_turns.is_empty() {
            continue;
        }
        let explicit_title = root
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .or(sess.title.as_deref());
        let title_fallback = if is_sub {
            first_user_clean.as_deref()
        } else {
            root_first_user
                .get(&root_sid)
                .map(|(_, _, s)| s.as_str())
                .or(first_user_clean.as_deref())
        };
        let title = derive_title(&root_sid, explicit_title, title_fallback);
        let thread_kind = classify_thread_kind(first_user_raw.as_deref(), is_sub);
        let m_eff = if sess.model.trim().is_empty() {
            "hermes".to_string()
        } else {
            sess.model.clone()
        };

        for (step, role, cleaned, utc_iso) in session_turns {
            let local_date = to_local_date(&utc_iso, &config.timezone_name);
            if let Some(df) = date_from
                && local_date.as_str() < df
            {
                continue;
            }
            if let Some(dt) = date_to
                && local_date.as_str() > dt
            {
                continue;
            }
            let char_count = cleaned.chars().count();
            turns.push(RawTurn {
                id: format!("{cid}:{step}"),
                conversation_id: cid.clone(),
                step_index: step,
                role,
                occurred_at: utc_iso,
                local_date,
                thread_title: title.clone(),
                workspace: workspace.clone(),
                content: cleaned,
                author_agent: author.clone(),
                model_name: m_eff.clone(),
                thread_kind: thread_kind.to_string(),
                is_subagent: is_sub,
                char_count,
            });
        }
    }

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

pub fn extract_grok_transcripts(
    config: &ChronicleConfig,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let root = &config.grok_sessions_dir;
    if !root.exists() {
        return Vec::new();
    }
    let mut files = Vec::new();
    if let Ok(ws_dirs) = fs::read_dir(root) {
        for ws in ws_dirs.flatten() {
            if !ws.path().is_dir() {
                continue;
            }
            if let Ok(sess_dirs) = fs::read_dir(ws.path()) {
                for sdir in sess_dirs.flatten() {
                    let ch = sdir.path().join("chat_history.jsonl");
                    if ch.is_file() && !file_mtime_older_than_date(&ch, date_from) {
                        files.push(ch);
                    }
                }
            }
        }
    }

    static GROK_VER_RE: OnceLock<Regex> = OnceLock::new();
    let ver_re = GROK_VER_RE.get_or_init(|| Regex::new(r"You are (Grok [0-9.]+)").expect("re"));

    let mut turns: Vec<RawTurn> = files
        .par_iter()
        .flat_map(|fp| {
            let Some(sess_dir) = fp.parent() else {
                return Vec::new();
            };
            let session_id = sess_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let cid = format!("gk:{session_id}");

            let mut explicit_title = String::new();
            let mut cwd = String::new();
            let summary_path = sess_dir.join("summary.json");
            if let Ok(s_txt) = fs::read_to_string(&summary_path)
                && let Ok(s_obj) = serde_json::from_str::<Value>(&s_txt)
            {
                explicit_title = s_obj
                    .get("session_summary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                cwd = s_obj
                    .get("info")
                    .and_then(|i| i.get("cwd"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            if cwd.is_empty()
                && let Some(ws_dir) = sess_dir.parent()
                && let Some(name) = ws_dir.file_name().and_then(|s| s.to_str())
            {
                cwd = percent_decode(name);
            }

            let mut prompt_ts = Vec::new();
            if let Ok(fh) = File::open(sess_dir.join("rewind_points.jsonl")) {
                for line in BufReader::new(fh).lines().map_while(Result::ok) {
                    if let Ok(rp) = serde_json::from_str::<Value>(&line)
                        && let Some(ts) = rp.get("created_at").and_then(Value::as_str)
                        && let Ok(dt) = parse_timestamp_utc(ts)
                    {
                        prompt_ts.push(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string());
                    }
                }
            }
            let fallback_ts = fp
                .metadata()
                .and_then(|m| m.modified())
                .map(|st| {
                    DateTime::<Utc>::from(st)
                        .format("%Y-%m-%dT%H:%M:%SZ")
                        .to_string()
                })
                .unwrap_or_else(|_| Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());

            let mut model_name = "grok-4.7".to_string();
            let mut raw_records: Vec<(i64, &'static str, String, String)> = Vec::new();
            let mut first_user_raw: Option<String> = None;
            let mut first_user_clean: Option<String> = None;
            let mut user_prompt_idx = 0usize;
            let mut current_ts = prompt_ts.first().cloned().unwrap_or(fallback_ts);
            let mut has_assistant = false;
            let mut step_idx: i64 = 0;

            let Ok(fh) = File::open(fp) else {
                return Vec::new();
            };
            for line in BufReader::new(fh).lines().map_while(Result::ok) {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(obj) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                let rtype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if rtype == "system" {
                    let sys_txt = obj.get("content").and_then(Value::as_str).unwrap_or("");
                    if let Some(cap) = ver_re.captures(sys_txt)
                        && let Some(m) = cap.get(1)
                    {
                        model_name = m.as_str().to_lowercase().replace(' ', "-");
                    }
                    continue;
                }
                if rtype == "user" {
                    if obj
                        .get("synthetic_reason")
                        .and_then(Value::as_str)
                        .is_some()
                    {
                        continue;
                    }
                    let raw_text = extract_text_blocks(obj.get("content"));
                    if !raw_text.contains("<user_query>") && raw_text.contains("<user_info>") {
                        continue;
                    }
                    if first_user_raw.is_none() {
                        first_user_raw = Some(raw_text.clone());
                    }
                    let cleaned = clean_user_content(&raw_text, 1600);
                    if cleaned.is_empty() {
                        continue;
                    }
                    if first_user_clean.is_none() {
                        first_user_clean = Some(cleaned.clone());
                    }
                    if let Some(ts) = prompt_ts.get(user_prompt_idx) {
                        current_ts = ts.clone();
                    }
                    user_prompt_idx += 1;
                    raw_records.push((step_idx, "user", cleaned, current_ts.clone()));
                    step_idx += 1;
                } else if rtype == "assistant" {
                    let raw_a = extract_text_blocks(obj.get("content"));
                    let cleaned = clean_assistant_content(&raw_a);
                    if cleaned.is_empty() {
                        continue;
                    }
                    has_assistant = true;
                    raw_records.push((step_idx, "assistant", cleaned, current_ts.clone()));
                    step_idx += 1;
                }
            }

            if !has_assistant || raw_records.is_empty() {
                return Vec::new();
            }
            let title = derive_title(
                &session_id,
                if explicit_title.is_empty() {
                    None
                } else {
                    Some(&explicit_title)
                },
                first_user_clean.as_deref(),
            );
            let workspace = workspace_label_from_path(&cwd);
            let thread_kind = classify_thread_kind(first_user_raw.as_deref(), false);

            let mut out = Vec::new();
            for (s_idx, role, cleaned, utc_iso) in raw_records {
                let local_date = to_local_date(&utc_iso, &config.timezone_name);
                if let Some(df) = date_from
                    && local_date.as_str() < df
                {
                    continue;
                }
                if let Some(dt) = date_to
                    && local_date.as_str() > dt
                {
                    continue;
                }
                let char_count = cleaned.chars().count();
                out.push(RawTurn {
                    id: format!("{cid}:{s_idx}"),
                    conversation_id: cid.clone(),
                    step_index: s_idx,
                    role: role.to_string(),
                    occurred_at: utc_iso,
                    local_date,
                    thread_title: title.clone(),
                    workspace: workspace.clone(),
                    content: cleaned,
                    author_agent: "grok".to_string(),
                    model_name: model_name.clone(),
                    thread_kind: thread_kind.to_string(),
                    is_subagent: false,
                    char_count,
                });
            }
            out
        })
        .collect();

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

/// Recursively collect `.jsonl` files under a directory.
fn collect_jsonl_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_jsonl_recursive(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
            out.push(p);
        }
    }
}

/// True for a Codex CLI user content block that is harness-injected context
/// rather than something the user typed: the AGENTS.md preamble
/// (`# AGENTS.md instructions for <dir>` + `<INSTRUCTIONS>…</INSTRUCTIONS>`),
/// and any whole block wrapped in one of [`CODEX_INJECTED_TAGS`]
/// (`<environment_context>…</environment_context>`, the older
/// `<user_instructions>…</user_instructions>`, interrupt/subagent/plugin/IDE
/// notices). Each is matched on both its opening and closing marker so a typed
/// message that merely mentions one of them is kept.
fn is_codex_injected_block(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("# AGENTS.md instructions") && t.ends_with("</INSTRUCTIONS>"))
        || CODEX_INJECTED_TAGS
            .iter()
            .any(|tag| t.starts_with(&format!("<{tag}>")) && t.ends_with(&format!("</{tag}>")))
}

/// Tags whose whole-block wrappers Codex CLI injects into user messages.
const CODEX_INJECTED_TAGS: [&str; 6] = [
    "environment_context",
    "user_instructions",
    "turn_aborted",
    "subagent_notification",
    "recommended_plugins",
    "user_action",
];

/// Text of a Codex CLI user message with harness-injected blocks dropped.
fn codex_user_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::Array(arr)) => {
            let kept: Vec<Value> = arr
                .iter()
                .filter(|blk| {
                    let text = blk
                        .as_str()
                        .or_else(|| blk.get("text").and_then(Value::as_str))
                        .unwrap_or("");
                    !is_codex_injected_block(text)
                })
                .cloned()
                .collect();
            extract_text_blocks(Some(&Value::Array(kept)))
        }
        Some(Value::String(s)) if is_codex_injected_block(s) => String::new(),
        other => extract_text_blocks(other),
    }
}

/// Extract OpenAI Codex CLI transcripts from `~/.codex/sessions/**/*.jsonl`.
///
/// Subagent rollouts (`session_meta.payload.source` is an object with a
/// `subagent` key, e.g. `{"subagent":"review"}` or
/// `{"subagent":{"thread_spawn":{...}}}`) are skipped unless
/// `include_subagents` is set, and otherwise marked `is_subagent`.
pub fn extract_codex_transcripts(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    if !config.codex_sessions_dir.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    collect_jsonl_recursive(&config.codex_sessions_dir, &mut files);
    files.retain(|fp| !file_mtime_older_than_date(fp, date_from));
    files.sort();

    let mut turns: Vec<RawTurn> = files
        .par_iter()
        .flat_map(|fp| {
            let Ok(text) = fs::read_to_string(fp) else {
                return Vec::new();
            };
            let mut session_id = fp
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("codex")
                .to_string();
            let mut cwd = String::new();
            let mut seen_session_meta = false;
            let mut is_sub = false;
            // Fallback chain: turn_context.model (latest before each message)
            // -> the session's first turn_context.model (for messages before
            // it) -> session_meta.model -> "codex".
            let mut meta_model: Option<String> = None;
            let mut ctx_model: Option<String> = None;
            let mut first_ctx_model: Option<String> = None;
            let mut first_user_raw: Option<String> = None;
            let mut first_user_clean: Option<String> = None;
            let mut raw_records: Vec<(i64, &str, String, String, Option<String>)> = Vec::new();
            let mut step_idx: i64 = 0;
            let mut has_assistant = false;

            let mtime_iso = fp
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| chrono::DateTime::from_timestamp(d.as_secs() as i64, 0))
                .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
                .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
            let mut last_ts = mtime_iso;

            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if let Some(ts) = obj.get("timestamp").and_then(Value::as_str)
                    && let Ok(norm) = normalize_iso(Some(ts))
                {
                    last_ts = norm;
                }
                let rtype = obj.get("type").and_then(Value::as_str).unwrap_or("");
                if rtype == "session_meta" {
                    // Forked rollouts (`forked_from_id`) embed the parent's
                    // session_meta after their own; only the first one names
                    // this file's session.
                    if seen_session_meta {
                        continue;
                    }
                    seen_session_meta = true;
                    let payload = obj.get("payload").unwrap_or(&obj);
                    if let Some(id) = payload.get("id").and_then(Value::as_str) {
                        session_id = id.to_string();
                    }
                    if let Some(c) = payload.get("cwd").and_then(Value::as_str) {
                        cwd = c.to_string();
                    }
                    if let Some(m) = payload.get("model").and_then(Value::as_str)
                        && !m.is_empty()
                    {
                        meta_model = Some(m.to_string());
                    }
                    is_sub = payload
                        .get("source")
                        .and_then(|s| s.get("subagent"))
                        .is_some();
                    if is_sub && !include_subagents {
                        return Vec::new();
                    }
                    continue;
                }
                if rtype == "turn_context" {
                    if let Some(m) = obj
                        .get("payload")
                        .and_then(|p| p.get("model"))
                        .and_then(Value::as_str)
                        && !m.is_empty()
                    {
                        ctx_model = Some(m.to_string());
                        if first_ctx_model.is_none() {
                            first_ctx_model = ctx_model.clone();
                        }
                    }
                    continue;
                }
                if rtype == "response_item" || rtype == "message" {
                    let payload = obj.get("payload").unwrap_or(&obj);
                    let role = payload.get("role").and_then(Value::as_str).unwrap_or("");
                    if role != "user" && role != "assistant" {
                        continue;
                    }
                    let raw_text = if role == "user" {
                        codex_user_text(payload.get("content"))
                    } else {
                        extract_text_blocks(payload.get("content"))
                    };
                    let cleaned = if role == "user" {
                        if first_user_raw.is_none() && !raw_text.trim().is_empty() {
                            first_user_raw = Some(raw_text.clone());
                        }
                        let c = clean_user_content(&raw_text, 6000);
                        if first_user_clean.is_none() && !c.is_empty() {
                            first_user_clean = Some(c.clone());
                        }
                        c
                    } else {
                        let c = clean_assistant_content(&raw_text);
                        if !c.is_empty() {
                            has_assistant = true;
                        }
                        c
                    };
                    if cleaned.is_empty() {
                        continue;
                    }
                    raw_records.push((
                        step_idx,
                        if role == "user" { "user" } else { "assistant" },
                        cleaned,
                        last_ts.clone(),
                        ctx_model.clone(),
                    ));
                    step_idx += 1;
                }
            }

            if !has_assistant || raw_records.is_empty() {
                return Vec::new();
            }
            let cid = format!("cx:{session_id}");
            let title = derive_title(&session_id, None, first_user_clean.as_deref());
            let workspace = workspace_label_from_path(&cwd);
            let thread_kind = classify_thread_kind(first_user_raw.as_deref(), is_sub);
            let fallback_model = first_ctx_model
                .or(meta_model)
                .unwrap_or_else(|| "codex".to_string());

            let mut out = Vec::new();
            for (s_idx, role, cleaned, utc_iso, model_name) in raw_records {
                let local_date = to_local_date(&utc_iso, &config.timezone_name);
                if let Some(df) = date_from
                    && local_date.as_str() < df
                {
                    continue;
                }
                if let Some(dt) = date_to
                    && local_date.as_str() > dt
                {
                    continue;
                }
                let eff_model = model_name.unwrap_or_else(|| fallback_model.clone());
                let author = resolve_extracted_agent(
                    if eff_model.is_empty() {
                        None
                    } else {
                        Some(&eff_model)
                    },
                    "codex",
                    config,
                );
                let char_count = cleaned.chars().count();
                out.push(RawTurn {
                    id: format!("{cid}:{s_idx}"),
                    conversation_id: cid.clone(),
                    step_index: s_idx,
                    role: role.to_string(),
                    occurred_at: utc_iso,
                    local_date,
                    thread_title: title.clone(),
                    workspace: workspace.clone(),
                    content: cleaned,
                    author_agent: author,
                    model_name: eff_model,
                    thread_kind: thread_kind.to_string(),
                    is_subagent: is_sub,
                    char_count,
                });
            }
            out
        })
        .collect();

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

/// Extract Cursor agent JSONL transcripts when present under `~/.cursor/projects/` or `<cursor_dir>/transcripts/`.
pub fn extract_cursor_transcripts(
    config: &ChronicleConfig,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let mut roots = vec![
        crate::config::home_dir().join(".cursor").join("projects"),
        config.cursor_dir.join("transcripts"),
    ];
    let mut files = Vec::new();
    for r in roots.drain(..) {
        if r.is_dir() {
            collect_jsonl_recursive(&r, &mut files);
        }
    }
    if files.is_empty() {
        return Vec::new();
    }
    files.sort();
    let author = config.resolve_agent(Some("cursor"));
    let mut out = Vec::new();
    for fp in &files {
        if let Ok(mut imported) =
            import_generic_transcript(fp, &author, &config.timezone_name, "cur")
        {
            imported.retain(|t| {
                date_from
                    .map(|df| t.local_date.as_str() >= df)
                    .unwrap_or(true)
                    && date_to
                        .map(|dt| t.local_date.as_str() <= dt)
                        .unwrap_or(true)
            });
            out.extend(imported);
        }
    }
    out.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    out
}

/// Generic JSONL or Markdown chat transcript importer (`kiroku import <path>`).
/// Supports JSONL lines with `{role, content|text, timestamp?}` OR Markdown sections (`## User` / `## Assistant` / `**User:**` / `**Assistant:**`).
pub fn import_generic_transcript(
    path: &Path,
    author_agent: &str,
    tz_name: &str,
    prefix: &str,
) -> anyhow::Result<Vec<RawTurn>> {
    let text = fs::read_to_string(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("import");
    let cid = format!("{prefix}:{stem}");
    let default_ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| chrono::DateTime::from_timestamp(d.as_secs() as i64, 0))
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(crate::storage::now_utc_iso);

    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let mut records: Vec<(i64, String, String, String)> = Vec::new();
    if ext == "jsonl" || ext == "ndjson" {
        let mut idx: i64 = 0;
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            let Ok(obj) = serde_json::from_str::<Value>(t) else {
                continue;
            };
            let role = obj
                .get("role")
                .or_else(|| obj.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if role != "user" && role != "assistant" {
                continue;
            }
            let raw = obj
                .get("content")
                .map(|v| extract_text_blocks(Some(v)))
                .or_else(|| obj.get("text").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            let cleaned = if role == "user" {
                clean_user_content(&raw, 6000)
            } else {
                clean_assistant_content(&raw)
            };
            if cleaned.is_empty() {
                continue;
            }
            let ts = obj
                .get("timestamp")
                .or_else(|| obj.get("occurred_at"))
                .and_then(Value::as_str)
                .and_then(|s| normalize_iso(Some(s)).ok())
                .unwrap_or_else(|| default_ts.clone());
            records.push((idx, role, cleaned, ts));
            idx += 1;
        }
    } else {
        // Simple Markdown transcript parser (`## User` / `## Assistant` / `**User:**` / `**Assistant:**`)
        let mut cur_role: Option<&str> = None;
        let mut cur_buf = String::new();
        let mut idx: i64 = 0;
        let flush = |role_opt: Option<&str>,
                     buf: &mut String,
                     idx: &mut i64,
                     recs: &mut Vec<(i64, String, String, String)>| {
            if let Some(r) = role_opt {
                let cleaned = if r == "user" {
                    clean_user_content(buf, 6000)
                } else {
                    clean_assistant_content(buf)
                };
                if !cleaned.is_empty() {
                    recs.push((*idx, r.to_string(), cleaned, default_ts.clone()));
                    *idx += 1;
                }
            }
            buf.clear();
        };
        for line in text.lines() {
            let l = line.trim();
            let low = l.to_lowercase();
            if low.starts_with("## user")
                || low.starts_with("### user")
                || low.starts_with("**user:**")
                || low.starts_with("user:")
            {
                flush(cur_role, &mut cur_buf, &mut idx, &mut records);
                cur_role = Some("user");
                if let Some((_, rest)) = l.split_once(':')
                    && !rest.trim().is_empty()
                {
                    cur_buf.push_str(rest.trim());
                    cur_buf.push('\n');
                }
            } else if low.starts_with("## assistant")
                || low.starts_with("### assistant")
                || low.starts_with("**assistant:**")
                || low.starts_with("assistant:")
            {
                flush(cur_role, &mut cur_buf, &mut idx, &mut records);
                cur_role = Some("assistant");
                if let Some((_, rest)) = l.split_once(':')
                    && !rest.trim().is_empty()
                {
                    cur_buf.push_str(rest.trim());
                    cur_buf.push('\n');
                }
            } else if cur_role.is_some() {
                cur_buf.push_str(line);
                cur_buf.push('\n');
            }
        }
        flush(cur_role, &mut cur_buf, &mut idx, &mut records);
    }

    let first_u = records.iter().find(|r| r.1 == "user").map(|r| r.2.as_str());
    let title = derive_title(stem, None, first_u);
    let mut out = Vec::with_capacity(records.len());
    for (s_idx, role, content, ts) in records {
        let local_date = to_local_date(&ts, tz_name);
        let char_count = content.chars().count();
        out.push(RawTurn {
            id: format!("{cid}:{s_idx}"),
            conversation_id: cid.clone(),
            step_index: s_idx,
            role,
            occurred_at: ts,
            local_date,
            thread_title: title.clone(),
            workspace: String::new(),
            content,
            author_agent: author_agent.to_string(),
            model_name: author_agent.to_string(),
            thread_kind: "direct".to_string(),
            is_subagent: false,
            char_count,
        });
    }
    Ok(out)
}

/// Write chronological per-lineage (or unified single-agent) history digests for `kiroku backfill-prepare`.
pub fn write_lineage_digests(
    turns: &[RawTurn],
    out_dir: &Path,
    single_mode: bool,
    target_agent: Option<&str>,
) -> anyhow::Result<BTreeMap<String, PathBuf>> {
    fs::create_dir_all(out_dir)?;
    let mut by_lineage: BTreeMap<String, BTreeMap<String, Vec<&RawTurn>>> = BTreeMap::new();
    let single_key = target_agent.unwrap_or("default").to_string();

    for t in turns {
        let key = if single_mode {
            single_key.clone()
        } else {
            t.author_agent.clone()
        };
        by_lineage
            .entry(key)
            .or_default()
            .entry(t.conversation_id.clone())
            .or_default()
            .push(t);
    }

    let mut paths = BTreeMap::new();
    for (lineage, convs) in by_lineage {
        let mut sessions: Vec<(String, String, Vec<&RawTurn>)> = convs
            .into_iter()
            .map(|(cid, mut ts)| {
                ts.sort_by_key(|t| t.step_index);
                let first_ts = ts
                    .first()
                    .map(|t| t.occurred_at.clone())
                    .unwrap_or_default();
                (first_ts, cid, ts)
            })
            .collect();
        sessions.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut lines = vec![
            format!("# Historical Session Digest — `{lineage}`"),
            String::new(),
            format!(
                "_Sessions: {} · Chronological (oldest → newest)_",
                sessions.len()
            ),
            String::new(),
        ];

        for (first_ts, cid, ts) in sessions {
            let title = ts
                .first()
                .map(|t| t.thread_title.as_str())
                .unwrap_or("Untitled");
            let ws = ts.first().map(|t| t.workspace.as_str()).unwrap_or("");
            let last_ts = ts.last().map(|t| t.occurred_at.as_str()).unwrap_or("");
            lines.push(format!("## `{first_ts}` — {title}"));
            lines.push(format!(
                "- **Conversation ID:** `{cid}` · **Turns:** {} · **Span:** `{first_ts}` → `{last_ts}`{}",
                ts.len(),
                if ws.is_empty() {
                    String::new()
                } else {
                    format!(" · **Workspace:** `{ws}`")
                }
            ));
            // Show opening exchange + final assistant turn (clipped cleanly) so backfill stays compact & accurate
            let sample_indices: Vec<usize> = if ts.len() <= 4 {
                (0..ts.len()).collect()
            } else {
                vec![0, 1, ts.len() - 2, ts.len() - 1]
            };
            for idx in sample_indices {
                let t = ts[idx];
                let flat: String = t.content.split_whitespace().collect::<Vec<_>>().join(" ");
                let clipped: String = flat.chars().take(360).collect();
                let ell = if flat.chars().count() > 360 {
                    "…"
                } else {
                    ""
                };
                lines.push(format!(
                    "  - `[step {} | {} | {}]` {clipped}{ell}",
                    t.step_index, t.role, t.id
                ));
            }
            lines.push(String::new());
        }

        let out_path = out_dir.join(format!("{lineage}_history.md"));
        fs::write(&out_path, lines.join("\n"))?;
        paths.insert(lineage, out_path);
    }

    Ok(paths)
}

pub struct AllHarnessesResult {
    pub turns: Vec<RawTurn>,
    pub counts: Value,
    pub by_agent: BTreeMap<String, usize>,
    pub harness_by_cid: HashMap<String, String>,
}

/// Extract Pi / Oh My Pi (`omp` / `pi`) JSONL sessions from `~/.omp/agent/sessions` and `~/.pi/agent/sessions`.
pub fn extract_pi_omp_transcripts(
    config: &ChronicleConfig,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for root in &config.pi_omp_dirs {
        if !root.is_dir() {
            continue;
        }
        let prefix = if root.to_string_lossy().contains(".omp") {
            "omp"
        } else {
            "pi"
        };
        let mut found = Vec::new();
        collect_jsonl_recursive(root, &mut found);
        for fp in found {
            if !file_mtime_older_than_date(&fp, date_from) {
                files.push((prefix.to_string(), fp));
            }
        }
    }
    if files.is_empty() {
        return Vec::new();
    }

    let mut turns: Vec<RawTurn> = files
        .par_iter()
        .flat_map(|(prefix, fp)| {
            let Ok(text) = fs::read_to_string(fp) else {
                return Vec::new();
            };
            let session_id = fp
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("session")
                .to_string();
            let cid = format!("{prefix}:{session_id}");
            let mut cwd = String::new();
            let mut model_name = String::new();
            let mut explicit_title = String::new();
            let mut first_user_raw: Option<String> = None;
            let mut first_user_clean: Option<String> = None;
            let mut raw_records: Vec<(i64, &'static str, String, String, String)> = Vec::new();
            let mut step_idx: i64 = 0;
            let mut has_assistant = false;

            let mtime_iso = fp
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| chrono::DateTime::from_timestamp(d.as_secs() as i64, 0))
                .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
                .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
            let mut last_ts = mtime_iso;

            for line in text.lines() {
                let t = line.trim();
                if t.is_empty() {
                    continue;
                }
                let Ok(obj) = serde_json::from_str::<Value>(t) else {
                    continue;
                };
                if let Some(ts) = obj.get("timestamp").and_then(Value::as_str)
                    && let Ok(norm) = normalize_iso(Some(ts))
                {
                    last_ts = norm;
                }
                if cwd.is_empty()
                    && let Some(c) = obj.get("cwd").and_then(Value::as_str)
                {
                    cwd = c.to_string();
                }
                if explicit_title.is_empty()
                    && let Some(ti) = obj
                        .get("title")
                        .or_else(|| obj.get("name"))
                        .and_then(Value::as_str)
                {
                    explicit_title = ti.to_string();
                }
                if let Some(m) = obj
                    .get("model")
                    .or_else(|| obj.get("modelId"))
                    .and_then(Value::as_str)
                    && !m.trim().is_empty()
                {
                    model_name = m.trim().to_string();
                }

                // Pi/OMP wraps chat turns either at top-level (`role`) or inside `message`
                let msg = obj.get("message").unwrap_or(&obj);
                if let Some(m) = msg.get("model").and_then(Value::as_str)
                    && !m.trim().is_empty()
                {
                    model_name = m.trim().to_string();
                }
                let role = msg
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase();
                if role != "user" && role != "assistant" {
                    continue;
                }
                let raw = extract_text_blocks(msg.get("content"));
                if raw.trim().is_empty() {
                    continue;
                }
                if role == "user" {
                    let cleaned = clean_user_content(&raw, 6000);
                    if !cleaned.is_empty() {
                        if first_user_raw.is_none() {
                            first_user_raw = Some(raw);
                            first_user_clean = Some(cleaned.clone());
                        }
                        raw_records.push((
                            step_idx,
                            "user",
                            cleaned,
                            last_ts.clone(),
                            model_name.clone(),
                        ));
                        step_idx += 1;
                    }
                } else {
                    let cleaned = clean_assistant_content(&raw);
                    if !cleaned.is_empty() {
                        has_assistant = true;
                        raw_records.push((
                            step_idx,
                            "assistant",
                            cleaned,
                            last_ts.clone(),
                            model_name.clone(),
                        ));
                        step_idx += 1;
                    }
                }
            }

            if raw_records.is_empty() || !has_assistant {
                return Vec::new();
            }
            // Pick the dominant (most frequent) model across assistant turns (falling back to all
            // turns, then last-seen `model_name`) so a trailing summarizer/sub-model does not
            // hijack the session's default lineage.
            let dominant_model = {
                let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
                for (ix, (_, role, _, _, m)) in raw_records.iter().enumerate() {
                    if *role == "assistant" && !m.is_empty() {
                        let e = counts.entry(m.as_str()).or_insert((0, ix));
                        e.0 += 1;
                    }
                }
                if counts.is_empty() {
                    for (ix, (_, _, _, _, m)) in raw_records.iter().enumerate() {
                        if !m.is_empty() {
                            let e = counts.entry(m.as_str()).or_insert((0, ix));
                            e.0 += 1;
                        }
                    }
                }
                counts
                    .into_iter()
                    .max_by(|(m_a, (cnt_a, first_a)), (m_b, (cnt_b, first_b))| {
                        cnt_a
                            .cmp(cnt_b)
                            .then_with(|| first_b.cmp(first_a))
                            .then_with(|| m_b.cmp(m_a))
                    })
                    .map(|(m, _)| m.to_string())
                    .unwrap_or_else(|| model_name.clone())
            };
            let session_agent = resolve_extracted_agent(
                if dominant_model.is_empty() {
                    None
                } else {
                    Some(&dominant_model)
                },
                prefix,
                config,
            );
            let title = derive_title(
                &session_id,
                if explicit_title.is_empty() {
                    None
                } else {
                    Some(&explicit_title)
                },
                first_user_clean.as_deref(),
            );
            let workspace = workspace_label_from_path(&cwd);
            let thread_kind = classify_thread_kind(first_user_raw.as_deref(), false);

            let mut out = Vec::new();
            for (s_idx, role, cleaned, utc_iso, m) in raw_records {
                let local_date = to_local_date(&utc_iso, &config.timezone_name);
                if let Some(df) = date_from
                    && local_date.as_str() < df
                {
                    continue;
                }
                if let Some(dt) = date_to
                    && local_date.as_str() > dt
                {
                    continue;
                }
                let m_eff = if m.is_empty() {
                    dominant_model.clone()
                } else {
                    m
                };
                let author = resolve_extracted_agent(
                    if m_eff.is_empty() { None } else { Some(&m_eff) },
                    &session_agent,
                    config,
                );
                let char_count = cleaned.chars().count();
                out.push(RawTurn {
                    id: format!("{cid}:{s_idx}"),
                    conversation_id: cid.clone(),
                    step_index: s_idx,
                    role: role.to_string(),
                    occurred_at: utc_iso,
                    local_date,
                    thread_title: title.clone(),
                    workspace: workspace.clone(),
                    content: cleaned,
                    author_agent: author,
                    model_name: m_eff,
                    thread_kind: thread_kind.to_string(),
                    is_subagent: false,
                    char_count,
                });
            }
            out
        })
        .collect();

    turns.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    turns
}

/// Returns `true` if a thread title is empty or a known harness/T3 boilerplate summary
/// (such as Antigravity's auto-titler summarizing T3's `<t3_code_instructions>` preamble).
pub fn is_boilerplate_thread_title(title: &str) -> bool {
    let low = title.trim().to_lowercase();
    if low.is_empty() {
        return true;
    }
    matches!(
        low.as_str(),
        "configure t3 code interaction mode"
            | "review t3 code interaction mode"
            | "t3 code interaction mode"
            | "new thread"
            | "untitled"
            | "untitled thread"
    ) || low.starts_with("t3 code instructions")
        || low.starts_with("t3 code browser")
        || low.starts_with("<t3_code_instructions>")
        || (low.contains("t3 code interaction mode") && low.len() <= 96)
}

fn synthesize_fallback_thread_title(cleaned_user_text: &str) -> Option<String> {
    let first_line = cleaned_user_text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !is_boilerplate_thread_title(l))?;
    let collapsed = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() || is_boilerplate_thread_title(&collapsed) {
        return None;
    }
    let clipped: String = collapsed.chars().take(72).collect();
    Some(clipped.trim().to_string())
}

/// Read T3 Code's `orchestration_v2_projection_threads` + `orchestration_v2_projection_provider_threads`
/// (read-only) and map every T3 `thread_id`, `nativeThreadRef.nativeId`, and `active_provider_thread_id`
/// token to its clean, non-boilerplate T3 thread title so provider-native extractors inherit real
/// titles instead of poisoned auto-summaries (Issue #29).
pub fn t3_native_title_map(t3_userdata_dir: &Path) -> HashMap<String, String> {
    let db_path = t3_userdata_dir.join("statev2.sqlite");
    let mut map: HashMap<String, String> = HashMap::new();
    if !db_path.is_file() {
        return map;
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return map;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));
    let mut thread_titles: HashMap<String, String> = HashMap::new();
    let t_sql = "SELECT thread_id, title, COALESCE(active_provider_thread_id, '') \
                 FROM orchestration_v2_projection_threads \
                 WHERE deleted_at IS NULL AND thread_id IS NOT NULL";
    if let Ok(mut stmt) = conn.prepare(t_sql)
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
    {
        for (tid, title, ptid) in rows.flatten() {
            let clean = title.trim();
            if is_boilerplate_thread_title(clean) {
                continue;
            }
            let title_s = clean.to_string();
            thread_titles.insert(tid.clone(), title_s.clone());
            map.insert(tid, title_s.clone());
            let ptid_t = ptid.trim();
            if !ptid_t.is_empty() {
                map.insert(ptid_t.to_string(), title_s.clone());
                if let Some(last) = ptid_t.rsplit(':').next()
                    && last.len() >= 8
                {
                    map.insert(last.to_string(), title_s.clone());
                }
            }
        }
    }
    if thread_titles.is_empty() {
        return map;
    }
    let p_sql = "SELECT thread_id, COALESCE(json_extract(payload_json, '$.nativeThreadRef.nativeId'), '') \
                 FROM orchestration_v2_projection_provider_threads \
                 WHERE thread_id IS NOT NULL";
    if let Ok(mut stmt) = conn.prepare(p_sql)
        && let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (tid, nid) in rows.flatten() {
            let nid_t = nid.trim();
            if nid_t.is_empty() {
                continue;
            }
            if let Some(title_s) = thread_titles.get(&tid) {
                map.insert(nid_t.to_string(), title_s.clone());
                if let Some((_, bare)) = nid_t.split_once(':')
                    && !bare.is_empty()
                {
                    map.insert(bare.to_string(), title_s.clone());
                }
            }
        }
    }
    map
}

/// Read T3 Code's `orchestration_v2_projection_provider_threads` table (read-only) and map each
/// T3 `thread_id` to its native provider session ID(s) (`$.nativeThreadRef.nativeId`), so we can
/// deduplicate `t3:` threads against provider-native extractors (`ag`, `cc`, `oc`, `gk`, `cx`).
pub fn t3_native_id_map(t3_userdata_dir: &Path) -> HashMap<String, Vec<String>> {
    let db_path = t3_userdata_dir.join("statev2.sqlite");
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    if !db_path.is_file() {
        return map;
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return map;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));
    let sql = "SELECT thread_id, COALESCE(json_extract(payload_json, '$.nativeThreadRef.nativeId'), '') \
               FROM orchestration_v2_projection_provider_threads \
               WHERE thread_id IS NOT NULL";
    if let Ok(mut stmt) = conn.prepare(sql)
        && let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (tid, nid) in rows.flatten() {
            let trimmed = nid.trim();
            if !trimmed.is_empty() {
                map.entry(tid).or_default().push(trimmed.to_string());
            }
        }
    }
    map
}

fn bare_cid_set(cids: &std::collections::HashSet<String>) -> std::collections::HashSet<String> {
    let mut bare = std::collections::HashSet::with_capacity(cids.len() * 2);
    for cid in cids {
        bare.insert(cid.clone());
        if let Some((_, rest)) = cid.split_once(':')
            && !rest.is_empty()
        {
            bare.insert(rest.to_string());
        }
    }
    bare
}

fn assistant_fingerprint(
    author: &str,
    local_date: &str,
    content: &str,
) -> (String, String, String) {
    let norm: String = content
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(64)
        .collect::<String>()
        .to_lowercase();
    (author.to_lowercase(), local_date.to_string(), norm)
}

/// Extract any T3 Code threads from `<t3_userdata_dir>/statev2.sqlite` (read-only) that were not
/// already captured by provider-native extractors (deduplicated via `already_extracted_cids` and
/// `orchestration_v2_projection_provider_threads.nativeThreadRef.nativeId`).
pub fn extract_t3_statev2_transcripts(
    config: &ChronicleConfig,
    already_extracted_cids: &std::collections::HashSet<String>,
    already_extracted_fingerprints: &std::collections::HashSet<(String, String, String)>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let db_path = config.t3_userdata_dir.join("statev2.sqlite");
    if !db_path.is_file() {
        return Vec::new();
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));

    let native_ids_by_thread = t3_native_id_map(&config.t3_userdata_dir);
    let bare_seen = bare_cid_set(already_extracted_cids);

    let mut projects: HashMap<String, String> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT project_id, workspace_root FROM projection_projects")
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        })
    {
        for r in rows.flatten() {
            projects.insert(r.0, workspace_label_from_path(&r.1));
        }
    }

    // Build thread metadata map
    struct T3Thread {
        title: String,
        workspace: String,
        provider: String,
        model: String,
        provider_thread_id: String,
    }
    let mut threads: HashMap<String, T3Thread> = HashMap::new();
    let t_sql = "SELECT thread_id, project_id, title, default_provider, COALESCE(active_provider_thread_id, ''), payload_json FROM orchestration_v2_projection_threads WHERE deleted_at IS NULL";
    if let Ok(mut stmt) = conn.prepare(t_sql)
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
    {
        for (tid, pid, title, prov, ptid, pjson) in rows.flatten() {
            let model = serde_json::from_str::<Value>(&pjson)
                .ok()
                .and_then(|v| {
                    v.get("modelSelection")
                        .and_then(|ms| ms.get("model"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let ws = projects.get(&pid).cloned().unwrap_or_default();
            threads.insert(
                tid,
                T3Thread {
                    title,
                    workspace: ws,
                    provider: prov,
                    model,
                    provider_thread_id: ptid,
                },
            );
        }
    }

    if threads.is_empty() {
        return Vec::new();
    }

    // Check whether a T3 thread's underlying native session was already extracted
    let thread_already_covered = |tid: &str, ptid: &str| -> bool {
        if bare_seen.contains(tid) {
            return true;
        }
        if let Some(nids) = native_ids_by_thread.get(tid) {
            for nid in nids {
                if bare_seen.contains(nid) {
                    return true;
                }
            }
        }
        if !ptid.is_empty() {
            for bare in &bare_seen {
                if bare.len() >= 8 && ptid.contains(bare.as_str()) {
                    return true;
                }
            }
        }
        false
    };

    // Fast indexed query on created_at when date_from is provided (with 1-day UTC safety margin)
    let sql_since: Option<String> = date_from.and_then(|df| {
        chrono::NaiveDate::parse_from_str(df.trim(), "%Y-%m-%d")
            .ok()
            .and_then(|d| d.checked_sub_days(chrono::Days::new(1)))
            .map(|d| format!("{}T00:00:00Z", d.format("%Y-%m-%d")))
    });

    // Detect stable deterministic tie-breaker column for full-thread ROW_NUMBER() ordinals so
    // incremental `date_from` slices NEVER reset `step_idx` to 0 and overwrite earlier days' turns!
    let msg_tie_col: &str = {
        let mut has_message_id = false;
        let mut has_id = false;
        if let Ok(mut stmt) =
            conn.prepare("PRAGMA table_info(orchestration_v2_projection_messages)")
            && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1))
        {
            for col in rows.flatten() {
                if col == "message_id" {
                    has_message_id = true;
                } else if col == "id" {
                    has_id = true;
                }
            }
        }
        if has_message_id {
            "message_id"
        } else if has_id {
            "id"
        } else {
            "rowid"
        }
    };

    struct T3MsgRow {
        ord: i64,
        role: String,
        created_at: String,
        text: String,
        thread_has_assistant: bool,
    }
    let mut by_thread: HashMap<String, Vec<T3MsgRow>> = HashMap::new();
    let msg_query_res: rusqlite::Result<()> = (|| {
        let sql = if sql_since.is_some() {
            format!(
                "SELECT thread_id, ord, role, created_at, content, thread_has_assistant FROM ( \
                    SELECT thread_id, \
                           ROW_NUMBER() OVER (PARTITION BY thread_id ORDER BY created_at ASC, {msg_tie_col} ASC) - 1 AS ord, \
                           role, \
                           created_at, \
                           COALESCE(json_extract(payload_json, '$.text'), search_text, '') AS content, \
                           MAX(CASE WHEN role = 'assistant' THEN 1 ELSE 0 END) OVER (PARTITION BY thread_id) AS thread_has_assistant \
                    FROM orchestration_v2_projection_messages \
                    WHERE streaming = 0 AND role IN ('user', 'assistant') \
                      AND thread_id IN ( \
                          SELECT DISTINCT thread_id \
                          FROM orchestration_v2_projection_messages \
                          WHERE streaming = 0 AND role IN ('user', 'assistant') AND created_at >= ?1 \
                      ) \
                ) \
                WHERE created_at >= ?1 \
                ORDER BY created_at ASC, ord ASC"
            )
        } else {
            format!(
                "SELECT thread_id, \
                        ROW_NUMBER() OVER (PARTITION BY thread_id ORDER BY created_at ASC, {msg_tie_col} ASC) - 1 AS ord, \
                        role, \
                        created_at, \
                        COALESCE(json_extract(payload_json, '$.text'), search_text, '') AS content, \
                        MAX(CASE WHEN role = 'assistant' THEN 1 ELSE 0 END) OVER (PARTITION BY thread_id) AS thread_has_assistant \
                 FROM orchestration_v2_projection_messages \
                 WHERE streaming = 0 AND role IN ('user', 'assistant') \
                 ORDER BY created_at ASC, ord ASC"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                T3MsgRow {
                    ord: r.get::<_, i64>(1)?,
                    role: r.get::<_, String>(2)?,
                    created_at: r.get::<_, String>(3)?,
                    text: r.get::<_, String>(4)?,
                    thread_has_assistant: r.get::<_, i64>(5).unwrap_or(0) != 0,
                },
            ))
        };
        if let Some(ref since) = sql_since {
            for (tid, row) in stmt.query_map(rusqlite::params![since], map_row)?.flatten() {
                by_thread.entry(tid).or_default().push(row);
            }
        } else {
            for (tid, row) in stmt.query_map([], map_row)?.flatten() {
                by_thread.entry(tid).or_default().push(row);
            }
        }
        Ok(())
    })();
    if msg_query_res.is_err() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (tid, msgs) in by_thread {
        let Some(tinfo) = threads.get(&tid) else {
            continue;
        };
        if thread_already_covered(&tid, &tinfo.provider_thread_id) {
            continue;
        }
        let default_lineage = match tinfo.provider.as_str() {
            "antigravity" => "gemini",
            "claudeAgent" => "claude",
            "codex" => "codex",
            "opencode" => "opencode",
            "grok" => "grok",
            _ => &config.default_agent_id,
        };
        let author = resolve_extracted_agent(
            if tinfo.model.is_empty() {
                None
            } else {
                Some(&tinfo.model)
            },
            default_lineage,
            config,
        );
        let cid = format!("t3:{tid}");
        let mut first_u_raw: Option<String> = None;
        let mut first_assistant_fp: Option<(String, String, String)> = None;
        let mut has_assistant = false;
        let mut recs = Vec::new();

        for T3MsgRow {
            ord,
            role,
            created_at,
            text,
            thread_has_assistant,
        } in msgs
        {
            if thread_has_assistant {
                has_assistant = true;
            }
            let utc_iso = normalize_iso(Some(&created_at)).unwrap_or(created_at);
            let cleaned = if role == "user" {
                let c = clean_user_content(&text, 6000);
                if first_u_raw.is_none() && !c.is_empty() {
                    first_u_raw = Some(text);
                }
                c
            } else {
                let c = clean_assistant_content(&text);
                if !c.is_empty() {
                    if first_assistant_fp.is_none() {
                        let ld = to_local_date(&utc_iso, &config.timezone_name);
                        let fp = assistant_fingerprint(&author, &ld, &c);
                        if fp.2.len() >= 24 {
                            first_assistant_fp = Some(fp);
                        }
                    }
                    has_assistant = true;
                }
                c
            };
            if cleaned.is_empty() {
                continue;
            }
            recs.push((ord, role, cleaned, utc_iso));
        }
        if !has_assistant {
            continue;
        }
        if let Some(ref fp) = first_assistant_fp
            && already_extracted_fingerprints.contains(fp)
        {
            continue;
        }
        let thread_kind = classify_thread_kind(first_u_raw.as_deref(), false);
        for (s_idx, role, cleaned, utc_iso) in recs {
            let local_date = to_local_date(&utc_iso, &config.timezone_name);
            if let Some(df) = date_from
                && local_date.as_str() < df
            {
                continue;
            }
            if let Some(dt) = date_to
                && local_date.as_str() > dt
            {
                continue;
            }
            let char_count = cleaned.chars().count();
            out.push(RawTurn {
                id: format!("{cid}:{s_idx}"),
                conversation_id: cid.clone(),
                step_index: s_idx,
                role,
                occurred_at: utc_iso,
                local_date,
                thread_title: tinfo.title.clone(),
                workspace: tinfo.workspace.clone(),
                content: cleaned,
                author_agent: author.clone(),
                model_name: tinfo.model.clone(),
                thread_kind: thread_kind.to_string(),
                is_subagent: false,
                char_count,
            });
        }
    }

    out.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });
    out
}

/// Extract generic `.jsonl` / `.md` chat exports from any user-configured `[paths] extra_transcript_dirs`
/// (e.g. exported Herdr pane logs or custom harnesses).
pub fn extract_extra_transcript_dirs(
    config: &ChronicleConfig,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<RawTurn> {
    let mut out = Vec::new();
    for dir in &config.extra_transcript_dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() || file_mtime_older_than_date(&p, date_from) {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if !matches!(ext.as_str(), "jsonl" | "ndjson" | "md" | "markdown") {
                continue;
            }
            if let Ok(turns) = import_generic_transcript(
                &p,
                &config.default_agent_id,
                &config.timezone_name,
                "ext",
            ) {
                for t in turns {
                    if let Some(df) = date_from
                        && t.local_date.as_str() < df
                    {
                        continue;
                    }
                    if let Some(dt) = date_to
                        && t.local_date.as_str() > dt
                    {
                        continue;
                    }
                    out.push(t);
                }
            }
        }
    }
    out
}

pub fn extract_all_harnesses(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> AllHarnessesResult {
    extract_all_harnesses_with_known(config, include_subagents, date_from, date_to, None)
}

pub fn extract_all_harnesses_with_known(
    config: &ChronicleConfig,
    include_subagents: bool,
    date_from: Option<&str>,
    date_to: Option<&str>,
    extra_known_cids: Option<&std::collections::HashSet<String>>,
) -> AllHarnessesResult {
    let mut ag = extract_antigravity_transcripts(config, include_subagents, date_from, date_to);
    let mut cc = extract_claude_transcripts(config, include_subagents, date_from, date_to);
    let mut oc = extract_opencode_transcripts(config, include_subagents, date_from, date_to);
    let bsk = extract_berserker_transcripts(config, date_from, date_to);
    let hm = extract_hermes_transcripts(config, include_subagents, date_from, date_to);
    let mut gk = extract_grok_transcripts(config, date_from, date_to);
    let mut cx = extract_codex_transcripts(config, include_subagents, date_from, date_to);
    let cur = extract_cursor_transcripts(config, date_from, date_to);
    let mut pi = extract_pi_omp_transcripts(config, date_from, date_to);

    // Enrich any native provider session hosted inside T3 Code with its clean title from
    // `orchestration_v2_projection_threads` whenever the native title is empty or boilerplate (Issue #29).
    let t3_titles = t3_native_title_map(&config.t3_userdata_dir);
    if !t3_titles.is_empty() {
        for slice in [&mut ag, &mut cc, &mut oc, &mut gk, &mut cx, &mut pi] {
            for t in slice.iter_mut() {
                let lookup = t3_titles.get(&t.conversation_id).or_else(|| {
                    t.conversation_id
                        .split_once(':')
                        .and_then(|(_, bare)| t3_titles.get(bare))
                });
                if let Some(clean_title) = lookup
                    && (is_boilerplate_thread_title(&t.thread_title)
                        || t.thread_title.starts_with("Thread "))
                {
                    t.thread_title = clean_title.clone();
                }
            }
        }
    }

    let mut seen_cids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_fps: std::collections::HashSet<(String, String, String)> =
        std::collections::HashSet::new();
    let mut first_asst_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(known) = extra_known_cids {
        for cid in known {
            seen_cids.insert(cid.clone());
        }
    }
    for slice in [&ag, &cc, &oc, &bsk, &hm, &gk, &cx, &cur, &pi] {
        for t in slice {
            seen_cids.insert(t.conversation_id.clone());
            if t.role == "assistant" && first_asst_seen.insert(t.conversation_id.clone()) {
                let fp = assistant_fingerprint(&t.author_agent, &t.local_date, &t.content);
                if fp.2.len() >= 24 {
                    seen_fps.insert(fp);
                }
            }
        }
    }
    let t3 = extract_t3_statev2_transcripts(config, &seen_cids, &seen_fps, date_from, date_to);
    let extra = extract_extra_transcript_dirs(config, date_from, date_to);

    let mut all = Vec::with_capacity(
        ag.len()
            + cc.len()
            + oc.len()
            + bsk.len()
            + hm.len()
            + gk.len()
            + cx.len()
            + cur.len()
            + pi.len()
            + t3.len()
            + extra.len(),
    );
    let (ag_n, cc_n, oc_n, bsk_n, hm_n, gk_n, cx_n, cur_n, pi_n, t3_n, extra_n) = (
        ag.len(),
        cc.len(),
        oc.len(),
        bsk.len(),
        hm.len(),
        gk.len(),
        cx.len(),
        cur.len(),
        pi.len(),
        t3.len(),
        extra.len(),
    );
    let mut harness_by_cid: HashMap<String, String> = HashMap::new();
    for (hname, slice) in [
        ("antigravity", &ag),
        ("claude_code", &cc),
        ("opencode", &oc),
        ("berserker", &bsk),
        ("hermes", &hm),
        ("grok", &gk),
        ("codex", &cx),
        ("cursor", &cur),
        ("pi_omp", &pi),
        ("t3_statev2", &t3),
        ("extra_dirs", &extra),
    ] {
        for t in slice {
            harness_by_cid
                .entry(t.conversation_id.clone())
                .or_insert_with(|| hname.to_string());
        }
    }
    all.extend(ag);
    all.extend(cc);
    all.extend(oc);
    all.extend(bsk);
    all.extend(hm);
    all.extend(gk);
    all.extend(cx);
    all.extend(cur);
    all.extend(pi);
    all.extend(t3);
    all.extend(extra);

    // Exclude Kiroku's own autonomous sleep-consolidation housekeeping runs across all harnesses
    // so sleep sessions never pollute raw_index or trigger self-referential 12h reflection loops.
    let sleep_meta_cids = sleep_meta_conversation_ids(&all);
    let sleep_excluded = if !sleep_meta_cids.is_empty() {
        let before = all.len();
        all.retain(|t| !sleep_meta_cids.contains(&t.conversation_id));
        before - all.len()
    } else {
        0
    };

    let counts = json!({
        "antigravity": ag_n,
        "claude_code": cc_n,
        "opencode": oc_n,
        "berserker": bsk_n,
        "hermes": hm_n,
        "grok": gk_n,
        "codex": cx_n,
        "cursor": cur_n,
        "pi_omp": pi_n,
        "t3_statev2": t3_n,
        "extra_dirs": extra_n,
        "sleep_excluded": sleep_excluded,
        "total": all.len(),
    });

    // Apply optional `[workspace_aliases]` persona routing across all 10 harnesses
    if !config.workspace_aliases.is_empty() {
        for t in &mut all {
            t.author_agent = config.apply_workspace_alias(&t.workspace, &t.author_agent);
        }
    }

    all.sort_by(|a, b| {
        a.occurred_at
            .cmp(&b.occurred_at)
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
            .then_with(|| a.step_index.cmp(&b.step_index))
    });

    let mut by_agent = BTreeMap::new();
    for t in &all {
        *by_agent.entry(t.author_agent.clone()).or_insert(0) += 1;
    }

    AllHarnessesResult {
        turns: all,
        counts,
        by_agent,
        harness_by_cid,
    }
}

/// Returns `true` when `content` begins with a Kiroku autonomous sleep-consolidation or Pass 2
/// dream-time prompt header (optionally wrapped in `<user_query>` / `<USER_REQUEST>` / `<user_request>`).
pub fn is_sleep_consolidation_prompt(content: &str) -> bool {
    let trimmed = content
        .trim_start()
        .trim_start_matches("<user_query>")
        .trim_start_matches("<USER_REQUEST>")
        .trim_start_matches("<user_request>")
        .trim_start();
    trimmed.starts_with("# Kiroku First-Person Sleep Consolidation")
        || trimmed.starts_with("# Kiroku Epistemic Sleep")
        || trimmed.starts_with("# Kiroku Independent Dream-Time")
}

/// Identify a Kiroku autonomous sleep-consolidation prompt strictly on a conversation's
/// opening user turn (`role == "user" && step_index <= 1`), so ordinary chats that merely
/// quote or discuss `# Kiroku First-Person Sleep Consolidation` mid-conversation are NEVER dropped!
/// For harnesses whose first user message has `step_index > 1` (e.g. OpenCode v2, where internal
/// setup parts precede ordinal 5), prefer [`sleep_meta_conversation_ids`].
pub fn is_sleep_consolidation_opening_turn(role: &str, step_index: i64, content: &str) -> bool {
    if role != "user" || step_index > 1 {
        return false;
    }
    is_sleep_consolidation_prompt(content)
}

/// Return the set of `conversation_id`s whose **earliest user turn** (`MIN(step_index)` among
/// `role == "user"`) starts with a Kiroku autonomous sleep prompt header. Works across every
/// harness—including OpenCode v2 where the opening user message starts at `step_index >= 5`—while
/// never dropping ordinary chats that merely discuss or quote sleep headers on later turns.
pub fn sleep_meta_conversation_ids(turns: &[RawTurn]) -> std::collections::HashSet<String> {
    let mut first_user_step: HashMap<&str, i64> = HashMap::new();
    for t in turns {
        if t.role == "user" {
            first_user_step
                .entry(t.conversation_id.as_str())
                .and_modify(|min_s| {
                    if t.step_index < *min_s {
                        *min_s = t.step_index;
                    }
                })
                .or_insert(t.step_index);
        }
    }
    turns
        .iter()
        .filter(|t| {
            t.role == "user"
                && first_user_step.get(t.conversation_id.as_str()) == Some(&t.step_index)
                && is_sleep_consolidation_prompt(&t.content)
        })
        .map(|t| t.conversation_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gemini_rig_lineage_inference() {
        for rig in ["neon", "argon", "hydrogen", "helium", "titanium", "carbon"] {
            for model in [format!("gemini-4-{rig}"), format!("Gemini 4 {rig} (High)")] {
                assert_eq!(infer_agent_from_model(Some(&model), "default"), rig);
            }
        }
        // Whole tokens only: a rig name inside a longer word is not a match.
        assert_eq!(
            infer_agent_from_model(Some("gemini-carbonara"), "default"),
            "gemini"
        );
    }

    #[test]
    fn test_glm_and_kimi_lineage_inference() {
        assert_eq!(
            infer_agent_from_model(Some("inference/glm-5.3-flash"), "opencode"),
            "glm"
        );
        assert_eq!(
            infer_agent_from_model(Some("inference/glm-5.4"), "opencode"),
            "glm"
        );
        assert_eq!(
            infer_agent_from_model(Some("inference/moonshotai/kimi-k3.1-pro"), "opencode"),
            "kimi"
        );
        assert_eq!(
            infer_agent_from_model(Some("inference/kimi-k3.1-pro-cyber"), "opencode"),
            "kimi"
        );
        assert_eq!(
            infer_agent_from_model(Some("moonshot-v1-128k"), "opencode"),
            "kimi"
        );
        // Whole tokens only for glm/kimi so unrelated substrings stay on default.
        assert_eq!(
            infer_agent_from_model(Some("my-aglm-model"), "opencode"),
            "opencode"
        );
        assert_eq!(
            infer_agent_from_model(Some("akimia-v1"), "opencode"),
            "opencode"
        );
    }

    #[test]
    fn test_extended_open_weight_model_family_inference() {
        assert_eq!(
            infer_agent_from_model(Some("mistralai/devstral-small"), "opencode"),
            "mistral"
        );
        assert_eq!(
            infer_agent_from_model(Some("codestral-2501"), "opencode"),
            "mistral"
        );
        assert_eq!(
            infer_agent_from_model(Some("minimax/minimax-m2.5"), "opencode"),
            "minimax"
        );
        assert_eq!(
            infer_agent_from_model(Some("google/gemma-3-27b-it"), "opencode"),
            "gemma"
        );
        assert_eq!(
            infer_agent_from_model(Some("nvidia/llama-3.3-nemotron-super"), "opencode"),
            "nemotron"
        );
        assert_eq!(
            infer_agent_from_model(Some("cohere/command-a-03-2025"), "opencode"),
            "cohere"
        );
        assert_eq!(
            infer_agent_from_model(Some("microsoft/phi-4-reasoning"), "opencode"),
            "phi"
        );
        assert_eq!(
            infer_agent_from_model(Some("zhipu/chatglm-4"), "opencode"),
            "glm"
        );
        assert_eq!(
            infer_agent_from_model(Some("dolphin-3"), "opencode"),
            "opencode"
        );
        assert_eq!(
            infer_agent_from_model(Some("my-gemma2x-custom"), "opencode"),
            "opencode"
        );
    }

    #[test]
    fn test_named_hermes_profile_binds_author_without_global_deepseek_bleed() {
        let td = tempfile::tempdir().unwrap();
        let data_dir = td.path().join("data");
        let hermes_home = td.path().join("hermes");
        let leona_dir = hermes_home.join("profiles/leona");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&leona_dir).unwrap();

        let db_path = leona_dir.join("state.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    source TEXT,
                    parent_session_id TEXT,
                    title TEXT,
                    model TEXT,
                    cwd TEXT,
                    started_at REAL,
                    archived INTEGER DEFAULT 0
                );
                CREATE TABLE messages (
                    session_id TEXT,
                    role TEXT,
                    content TEXT,
                    timestamp REAL,
                    active INTEGER DEFAULT 1,
                    compacted INTEGER DEFAULT 0
                );
                INSERT INTO sessions VALUES
                    ('s-ds', 'local', NULL, 'DeepSeek chat', 'deepseek/deepseek-v4.1-flash-1017', '/tmp', 1795450000, 0),
                    ('s-grok', 'local', NULL, 'Grok chat', 'grok-4.7', '/tmp', 1795450100, 0);
                INSERT INTO messages VALUES
                    ('s-ds', 'user', 'hi leona on deepseek', 1795450001, 1, 0),
                    ('s-ds', 'assistant', 'hey', 1795450002, 1, 0),
                    ('s-grok', 'user', 'hi leona on grok', 1795450101, 1, 0),
                    ('s-grok', 'assistant', 'still me', 1795450102, 1, 0);
                "#,
            )
            .unwrap();
        }

        let mut cfg = ChronicleConfig::for_test(data_dir);
        cfg.hermes_home = hermes_home;
        cfg.hermes_state_db = td.path().join("no-default.db");
        cfg.hermes_profiles = vec!["leona".to_string()];
        // No blanket `deepseek = "leona"` alias — OpenCode inference DeepSeek & Cyber stay separate!
        cfg.agent_aliases.insert("opencode".into(), "savant".into());
        cfg.agent_aliases.insert(
            "inference/deepseek-v4.1-flash-1017-cyber".into(),
            "deepseek-cyber".into(),
        );
        cfg.agent_aliases
            .insert("inference/kimi-k3.1-pro-cyber".into(), "kimi-cyber".into());

        let turns = extract_hermes_transcripts(&cfg, false, None, None);
        assert_eq!(turns.len(), 4);
        assert!(
            turns.iter().all(|t| t.author_agent == "leona"),
            "all named-profile Hermes turns (including grok-4.7 & deepseek) must bind to `leona`: {turns:#?}"
        );

        // Meanwhile OpenCode inference.net models never bleed into `leona` or `savant`.
        assert_eq!(
            resolve_extracted_agent(Some("inference/deepseek-v4.1-flash-1017"), "opencode", &cfg),
            "deepseek"
        );
        assert_eq!(
            resolve_extracted_agent(
                Some("inference/deepseek-v4.1-flash-1017-cyber"),
                "opencode",
                &cfg
            ),
            "deepseek-cyber"
        );
        assert_eq!(
            resolve_extracted_agent(Some("inference/glm-5.4"), "opencode", &cfg),
            "glm"
        );
        assert_eq!(
            resolve_extracted_agent(Some("inference/moonshotai/kimi-k3.1-pro"), "opencode", &cfg),
            "kimi"
        );
        assert_eq!(
            resolve_extracted_agent(Some("inference/kimi-k3.1-pro-cyber"), "opencode", &cfg),
            "kimi-cyber"
        );

        // Explicit `[aliases]` on a profile name still works (e.g. profile `leona` -> `leona-alt`).
        cfg.agent_aliases.insert("leona".into(), "leona-alt".into());
        let aliased = extract_hermes_transcripts(&cfg, false, None, None);
        assert!(aliased.iter().all(|t| t.author_agent == "leona-alt"));
    }

    #[test]
    fn test_extract_berserker_transcripts_and_lineage_routing() {
        let td = tempfile::tempdir().unwrap();
        let db_path = td.path().join("sessions.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY NOT NULL,
                task TEXT NOT NULL,
                model TEXT NOT NULL,
                profile TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'running',
                created TEXT NOT NULL,
                updated TEXT NOT NULL,
                last_step INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE messages (
                session_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                role TEXT NOT NULL,
                json TEXT NOT NULL,
                PRIMARY KEY (session_id, seq)
            );",
        )
        .unwrap();

        conn.execute(
            "INSERT INTO sessions VALUES (?1, ?2, ?3, ?4, 'done', ?5, ?5, 1)",
            rusqlite::params![
                "bsk-sess-1",
                "Audit IDOR on orders endpoint",
                "deepseek-v4.1-flash-1214-cyber",
                "deepseek",
                "2027-01-01T10:34:23.700404Z"
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages VALUES (?1, 0, 'user', ?2)",
            rusqlite::params![
                "bsk-sess-1",
                r#"{"role":"user","content":"Check /api/orders/{id} for IDOR."}"#
            ],
        )
        .unwrap();
        // Tool-call-only assistant message (content: null) should be skipped cleanly.
        conn.execute(
            "INSERT INTO messages VALUES (?1, 1, 'assistant', ?2)",
            rusqlite::params![
                "bsk-sess-1",
                r#"{"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"http_fetch","arguments":"{}"}}]}"#
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages VALUES (?1, 2, 'tool', ?2)",
            rusqlite::params!["bsk-sess-1", r#"{"role":"tool","content":"HTTP 200"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages VALUES (?1, 3, 'assistant', ?2)",
            rusqlite::params![
                "bsk-sess-1",
                r#"{"role":"assistant","content":"Confirmed IDOR: account B reads account A order #42."}"#
            ],
        )
        .unwrap();

        // Session with no assistant text should be skipped.
        conn.execute(
            "INSERT INTO sessions VALUES ('bsk-empty', 'Empty', 'deepseek-flash', 'deepseek', 'running', '2027-01-01T11:00:00Z', '2027-01-01T11:00:00Z', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages VALUES ('bsk-empty', 0, 'user', '{\"role\":\"user\",\"content\":\"hello\"}')",
            [],
        )
        .unwrap();

        let mut cfg = ChronicleConfig::for_test(td.path().to_path_buf());
        cfg.berserker_db_path = db_path;
        cfg.agent_aliases.insert(
            "deepseek-v4.1-flash-1214-cyber".into(),
            "deepseek-cyber".into(),
        );

        let turns = extract_berserker_transcripts(&cfg, None, None);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].conversation_id, "bsk:bsk-sess-1");
        assert_eq!(turns[0].role, "user");
        assert_eq!(turns[0].author_agent, "deepseek-cyber");
        assert_eq!(turns[0].model_name, "deepseek-v4.1-flash-1214-cyber");
        assert_eq!(turns[0].workspace, "berserker");
        assert_eq!(turns[0].thread_title, "Audit IDOR on orders endpoint");
        assert_eq!(turns[1].role, "assistant");
        assert!(turns[1].content.contains("Confirmed IDOR"));

        // End-to-end extract_all_harnesses includes berserker counts cleanly.
        let res = extract_all_harnesses(&cfg, false, None, None);
        assert_eq!(res.counts["berserker"], 2);
        assert_eq!(res.turns.len(), 2);
    }
}
