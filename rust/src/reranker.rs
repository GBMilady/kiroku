//! Optional cross-encoder reranker stage (`[reranker]` in config.toml).
//!
//! Calls a `/v1/rerank`-style HTTP endpoint (llama-server `--reranking`, TEI, Infinity, Jina,
//! Cohere-compatible gateways) and returns per-document relevance scores. Scores may be raw
//! logits (negative, unbounded); callers must only rely on their relative order.
//!
//! Privacy boundary: callers only pass hits that survived `hydrate_hit` visibility filtering, so
//! another agent's `visibility = "private"` items are never sent. The calling agent's *own*
//! private items are still sent during their own search, so prefer a local/trusted reranker when
//! storing sensitive private memories.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::config::RerankerSection;

/// Documents are never cut below this many characters when retrying a "too large" rejection.
pub const RETRY_FLOOR_CHARS: usize = 256;

/// Reuse a pooled `ureq::Agent` per timeout bucket instead of building a fresh client on every search.
fn cached_agent(timeout_secs: u64) -> ureq::Agent {
    static AGENTS: OnceLock<Mutex<HashMap<u64, ureq::Agent>>> = OnceLock::new();
    let timeout = timeout_secs.max(1);
    let map = AGENTS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        return guard
            .entry(timeout)
            .or_insert_with(|| {
                ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(timeout.clamp(1, 5)))
                    .timeout(Duration::from_secs(timeout))
                    .build()
            })
            .clone();
    }
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(timeout.clamp(1, 5)))
        .timeout(Duration::from_secs(timeout))
        .build()
}

/// Score `docs` (`(header, body)` pairs) against `query`. Each document sent is the header plus
/// the query-relevant window of the body, capped at `max_doc_chars`. If the server rejects the
/// batch as too large (413, or 400/422/500 mentioning too large / batch size / context), the
/// cap is halved and the call retried, down to [`RETRY_FLOOR_CHARS`].
///
/// Returns `(document_index, score)` pairs in the order the server returned them (callers
/// sort). Indices outside `docs` are dropped.
pub fn rerank(
    cfg: &RerankerSection,
    query: &str,
    docs: &[(String, String)],
) -> Result<Vec<(usize, f64)>> {
    if docs.is_empty() {
        return Ok(Vec::new());
    }
    if !cfg.backend.trim().eq_ignore_ascii_case("http") {
        return Err(anyhow!(
            "unsupported reranker backend {:?} (only \"http\" is supported)",
            cfg.backend
        ));
    }
    let url = cfg
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("[reranker] url is not set"))?;
    let agent = cached_agent(cfg.timeout_secs);
    let terms = query_terms(query);
    let mut cap = cfg.max_doc_chars.max(1);
    loop {
        let documents: Vec<String> = docs
            .iter()
            .map(|(h, b)| build_document(h, b, &terms, cap))
            .collect();
        match post_rerank(&agent, url, cfg, query, &documents) {
            Ok(resp) => {
                let scored = parse_rerank_response(&resp, documents.len())?;
                if scored.is_empty() {
                    return Err(anyhow!("reranker returned no usable scores"));
                }
                return Ok(scored);
            }
            Err((true, _)) if cap > RETRY_FLOOR_CHARS => {
                cap = (cap / 2).max(RETRY_FLOOR_CHARS);
            }
            Err((_, e)) => return Err(e),
        }
    }
}

/// One POST; the error flag says whether the server rejected the input as too large.
fn post_rerank(
    agent: &ureq::Agent,
    url: &str,
    cfg: &RerankerSection,
    query: &str,
    documents: &[String],
) -> std::result::Result<Value, (bool, anyhow::Error)> {
    let mut req = agent.post(url).set("Content-Type", "application/json");
    if let Some(ref key) = cfg.api_key
        && !key.trim().is_empty()
    {
        req = req.set("Authorization", &format!("Bearer {}", key.trim()));
    }
    let body = json!({
        "model": cfg.model.clone().unwrap_or_default(),
        "query": query,
        "documents": documents,
        "top_n": documents.len(),
    });
    match req.send_json(body) {
        Ok(resp) => resp
            .into_json()
            .map_err(|e| (false, anyhow!("reranker invalid JSON: {e}"))),
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            let short: String = text.chars().take(200).collect();
            Err((
                is_too_large(code, &text),
                anyhow!("reranker request failed ({url}): HTTP {code}: {short}"),
            ))
        }
        Err(e) => Err((false, anyhow!("reranker request failed ({url}): {e}"))),
    }
}

fn is_too_large(code: u16, body: &str) -> bool {
    if code == 413 {
        return true;
    }
    if !matches!(code, 400 | 422 | 500) {
        return false;
    }
    let b = body.to_lowercase();
    b.contains("too large")
        || b.contains("too long")
        || b.contains("batch size")
        || b.contains("context")
}

/// Accepts Cohere/Jina/llama-server `{"results": [{"index", "relevance_score"}]}` and
/// TEI `[{"index", "score"}]` shapes (`{"data": [...]}` is tolerated too).
pub fn parse_rerank_response(resp: &Value, n_docs: usize) -> Result<Vec<(usize, f64)>> {
    let items = resp
        .as_array()
        .or_else(|| resp.get("results").and_then(Value::as_array))
        .or_else(|| resp.get("data").and_then(Value::as_array))
        .ok_or_else(|| {
            anyhow!("reranker response has neither a 'results' array nor a top-level array")
        })?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(idx) = item.get("index").and_then(Value::as_u64) else {
            continue;
        };
        let Some(score) = item
            .get("relevance_score")
            .or_else(|| item.get("score"))
            .and_then(Value::as_f64)
        else {
            continue;
        };
        let idx = idx as usize;
        if idx < n_docs && score.is_finite() && !out.iter().any(|(i, _)| *i == idx) {
            out.push((idx, score));
        }
    }
    Ok(out)
}

/// `header` (at most half the cap) + blank line + the query-relevant window of `body`,
/// at most `cap` characters in total.
pub fn build_document(header: &str, body: &str, terms: &HashSet<String>, cap: usize) -> String {
    let header: String = header.trim().chars().take(cap / 2).collect();
    if header.is_empty() {
        return select_window(body.trim(), terms, cap);
    }
    let width = cap.saturating_sub(header.chars().count() + 2);
    let window = select_window(body.trim(), terms, width);
    if window.is_empty() {
        header
    } else {
        format!("{header}\n\n{window}")
    }
}

/// Query terms for window selection: lowercased word tokens (2+ chars) for space-separated
/// scripts and character bigrams for CJK runs (a lone CJK character is kept as a unigram).
pub fn query_terms(query: &str) -> HashSet<String> {
    let chars: Vec<char> = query.chars().collect();
    tokenize(&chars).into_iter().map(|(_, _, t)| t).collect()
}

/// The `width`-character window of `body` (step ~1/4 window) that covers the most distinct
/// query terms (ties: more occurrences, then earliest). Falls back to the start of `body` when
/// no window overlaps the query.
pub fn select_window(body: &str, terms: &HashSet<String>, width: usize) -> String {
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= width {
        return body.to_string();
    }
    if width == 0 {
        return String::new();
    }
    // TODO: once chunked embeddings land, use the best-matching embedding chunk as the window
    // (it is a better relevance signal than lexical overlap).
    let matches: Vec<(usize, usize, String)> = tokenize(&chars)
        .into_iter()
        .filter(|(_, _, t)| terms.contains(t))
        .collect();
    let mut best_start = 0usize;
    if !matches.is_empty() {
        let step = (width / 4).max(1);
        let last_start = chars.len() - width;
        let mut starts: Vec<usize> = (0..=last_start).step_by(step).collect();
        if starts.last() != Some(&last_start) {
            starts.push(last_start);
        }
        let mut best = (0usize, 0usize);
        for s in starts {
            let e = s + width;
            let mut distinct: HashSet<&str> = HashSet::new();
            let mut total = 0usize;
            for (ts, te, t) in &matches {
                if *ts >= s && *te <= e {
                    distinct.insert(t.as_str());
                    total += 1;
                }
            }
            if (distinct.len(), total) > best {
                best = (distinct.len(), total);
                best_start = s;
            }
        }
    }
    chars[best_start..best_start + width].iter().collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF // Hiragana, Katakana
        | 0x31F0..=0x31FF // Katakana phonetic extensions
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0xFF66..=0xFF9F // Half-width Katakana
        | 0x20000..=0x2FA1F) // CJK Extensions B+
}

/// `(start_char, end_char, term)` tokens: lowercased alphanumeric words (2+ chars) and CJK
/// character bigrams.
fn tokenize(chars: &[char]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if is_cjk(c) {
            let s = i;
            while i < n && is_cjk(chars[i]) {
                i += 1;
            }
            if i - s == 1 {
                out.push((s, i, chars[s].to_string()));
            } else {
                for j in s..i - 1 {
                    out.push((j, j + 2, chars[j..j + 2].iter().collect()));
                }
            }
        } else if c.is_alphanumeric() {
            let s = i;
            while i < n && chars[i].is_alphanumeric() && !is_cjk(chars[i]) {
                i += 1;
            }
            if i - s >= 2 {
                let word: String = chars[s..i].iter().collect();
                out.push((s, i, word.to_lowercase()));
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Cheap reachability probe for `kiroku doctor`: one tiny rerank call (never includes the key).
pub fn probe(cfg: &RerankerSection) -> Value {
    let mut probe_cfg = cfg.clone();
    probe_cfg.timeout_secs = cfg.timeout_secs.clamp(1, 5);
    match rerank(
        &probe_cfg,
        "kiroku doctor probe",
        &[("kiroku doctor probe".to_string(), String::new())],
    ) {
        Ok(_) => json!({"reachable": true, "error": null}),
        Err(e) => json!({"reachable": false, "error": e.to_string()}),
    }
}
