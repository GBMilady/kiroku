//! Local embedding backends:
//! - `OnnxBgeEmbedder`: native zero-cloud ONNX `bge-small-en-v1.5` (`ort` + `tokenizers`) with graceful FTS-only degradation
//! - `HttpOpenAiEmbedder`: optional local OpenAI-compatible HTTP endpoint (`llama-server`, Ollama, LM Studio)
//! - `HashEmbedder`: deterministic zero-dependency SHA-256 n-gram embedder (for unit tests)
//!
//! Long items are embedded as several overlapping chunks (`chunk_text`), each repeating the item's
//! short header; search scores an item by its best chunk.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

use crate::config::ChronicleConfig;

/// Retrieval instruction the English BGE v1.5 models expect on queries (never on documents).
pub const BGE_EN_QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
/// Default chunk window for every backend. It fits the built-in 512-token ONNX model, and larger
/// windows dilute matches on long-context HTTP models too (bge-m3 needle cosine: 0.588 at 600
/// chars, 0.565 at 1500, 0.522 at 4000).
pub const DEFAULT_CHUNK_CHARS: usize = 1500;
/// Floor for `chunk_chars` and for the "input too large" re-chunking fallback.
pub const MIN_CHUNK_CHARS: usize = 200;
/// Upper bound on vectors stored per item, so one pasted multi-MB log cannot flood the slab.
/// Text past this many windows stays reachable through FTS5 only.
pub const MAX_CHUNKS_PER_ITEM: usize = 64;
const HTTP_MAX_BATCH: usize = 32;
const HTTP_MAX_ATTEMPTS: u32 = 3;
const HTTP_RETRY_BASE_MS: u64 = 250;

/// How an embedding failure should be handled by callers that embed many items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedErrorKind {
    /// One input exceeded the backend's context/batch limit: re-chunk it smaller.
    TooLarge,
    /// The backend is unreachable or misconfigured (e.g. vector size mismatch): isolating
    /// single items cannot help, so the whole pass stops.
    Fatal,
}

#[derive(Debug)]
pub struct EmbedError {
    pub kind: EmbedErrorKind,
    pub message: String,
}

impl fmt::Display for EmbedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EmbedError {}

fn embed_err(kind: EmbedErrorKind, message: String) -> anyhow::Error {
    anyhow::Error::new(EmbedError { kind, message })
}

/// Classify an embedder error (`None` = an ordinary per-input failure).
pub fn embed_error_kind(err: &anyhow::Error) -> Option<EmbedErrorKind> {
    err.downcast_ref::<EmbedError>().map(|e| e.kind)
}

/// Built-in query prefix for a model name when `[embedder] query_prefix` is unset: only the
/// English BGE models (`bge-{small,base,large}-en`, v1 and v1.5) get the BGE instruction.
/// `bge-m3` and every other model get none.
pub fn default_query_prefix(model_name: &str) -> Option<&'static str> {
    let m = model_name.to_ascii_lowercase();
    ["bge-small-en", "bge-base-en", "bge-large-en"]
        .iter()
        .any(|p| m.contains(p))
        .then_some(BGE_EN_QUERY_PREFIX)
}

/// Built-in semantic-search cosine floor for a model when `[embedder] min_similarity` is unset.
/// Cosine scales are model-specific: English BGE (`bge-{small,base,large}-en*`) scores relevant
/// text high, so it keeps 0.62; the `hash-*` test embedder uses 0.05; every other model gets 0.30
/// (bge-m3 scores correct matches around 0.43-0.59).
pub fn default_min_similarity(model_name: &str) -> f32 {
    if model_name.starts_with("hash-") {
        0.05
    } else if default_query_prefix(model_name).is_some() {
        0.62
    } else {
        0.30
    }
}

/// Effective semantic-search cosine floor: configured `min_similarity` (clamped to 0..1) or the
/// model default.
pub fn min_similarity(config: &ChronicleConfig, model_name: &str) -> f32 {
    config
        .embedding_min_similarity
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or_else(|| default_min_similarity(model_name))
}

/// Query/document prefixes applied by the ONNX and HTTP embedders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmbedPrefixes {
    pub query: String,
    pub doc: String,
}

impl EmbedPrefixes {
    /// Explicit values win (an explicit `""` disables); otherwise `default_query_prefix` and no doc prefix.
    pub fn resolve(model_name: &str, query: Option<&str>, doc: Option<&str>) -> Self {
        Self {
            query: query
                .map(str::to_string)
                .unwrap_or_else(|| default_query_prefix(model_name).unwrap_or("").to_string()),
            doc: doc.map(str::to_string).unwrap_or_default(),
        }
    }

    fn from_config(config: &ChronicleConfig) -> Self {
        Self::resolve(
            &config.embedding_model,
            config.embedding_query_prefix.as_deref(),
            config.embedding_doc_prefix.as_deref(),
        )
    }
}

fn with_prefix(prefix: &str, texts: &[String]) -> Vec<String> {
    texts.iter().map(|t| format!("{prefix}{t}")).collect()
}

/// Effective `(chunk_chars, chunk_overlap_chars)` for the configured backend.
pub fn chunk_params(config: &ChronicleConfig) -> (usize, usize) {
    let chars = config
        .embedding_chunk_chars
        .unwrap_or(DEFAULT_CHUNK_CHARS)
        .max(MIN_CHUNK_CHARS);
    let overlap = config
        .embedding_chunk_overlap_chars
        .unwrap_or(chars * 15 / 100)
        .min(chars / 2);
    (chars, overlap)
}

/// Split `header + body` into overlapping windows of at most ~`chunk_chars` characters, repeating
/// `header` at the start of every chunk. An item that fits yields exactly `[header + body]`, the
/// same canonical text single-vector embeddings always used. Windows prefer to end on whitespace.
///
/// Limits count Unicode scalar values, not tokens: English averages ~4 chars per token, but CJK text
/// is close to 1 char per token, so CJK-heavy stores on a 512-token model want `chunk_chars` ≈ 400.
pub fn chunk_text(
    header: &str,
    body: &str,
    chunk_chars: usize,
    overlap_chars: usize,
) -> Vec<String> {
    let header_len = header.chars().count();
    let offsets: Vec<usize> = body
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(body.len()))
        .collect();
    let n = offsets.len() - 1;
    if n == 0 || header_len + n <= chunk_chars {
        return vec![format!("{header}{body}")];
    }
    let window = chunk_chars
        .saturating_sub(header_len)
        .max(chunk_chars / 4)
        .max(1);
    let overlap = overlap_chars.min(window / 2);
    let mut out = Vec::new();
    let mut start = 0usize;
    loop {
        let mut end = (start + window).min(n);
        if end < n {
            let floor = end - window / 5;
            if let Some(ws) = (floor + 1..end)
                .rev()
                .find(|&i| body[offsets[i]..].starts_with(char::is_whitespace))
            {
                end = ws;
            }
        }
        out.push(format!("{header}{}", &body[offsets[start]..offsets[end]]));
        if end >= n || out.len() >= MAX_CHUNKS_PER_ITEM {
            break;
        }
        start = end.saturating_sub(overlap).max(start + 1);
    }
    out
}

/// Embed `texts`, isolating failures: when a batch errors, split it in halves recursively so one
/// bad input cannot sink its neighbours. Returns one result per input, in order. A `Fatal` error
/// (backend down or misconfigured) is returned as the outer `Err` instead of being bisected.
pub fn embed_documents_isolated(
    emb: &dyn Embedder,
    texts: &[String],
) -> Result<Vec<Result<Vec<f32>>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let err = match emb.embed_documents(texts) {
        Ok(vecs) if vecs.len() == texts.len() => return Ok(vecs.into_iter().map(Ok).collect()),
        Ok(vecs) => anyhow!(
            "embedder returned {} vectors for {} inputs",
            vecs.len(),
            texts.len()
        ),
        Err(e) if embed_error_kind(&e) == Some(EmbedErrorKind::Fatal) => return Err(e),
        Err(e) => e,
    };
    if texts.len() == 1 {
        return Ok(vec![Err(err)]);
    }
    let mid = texts.len() / 2;
    let mut out = embed_documents_isolated(emb, &texts[..mid])?;
    out.extend(embed_documents_isolated(emb, &texts[mid..])?);
    Ok(out)
}

/// Embed one item as chunks. If any chunk is rejected as too large, re-chunk the item at half the
/// window (down to `MIN_CHUNK_CHARS`) before giving up; other errors are returned as-is.
pub fn embed_item_chunks(
    emb: &dyn Embedder,
    header: &str,
    body: &str,
    chunk_chars: usize,
    overlap_chars: usize,
) -> Result<Vec<Vec<f32>>> {
    let mut size = chunk_chars.max(1);
    loop {
        let overlap = overlap_chars * size / chunk_chars.max(1);
        let texts = chunk_text(header, body, size, overlap);
        let results = embed_documents_isolated(emb, &texts)?;
        let too_large = results
            .iter()
            .any(|r| r.as_ref().err().and_then(embed_error_kind) == Some(EmbedErrorKind::TooLarge));
        if too_large && size > MIN_CHUNK_CHARS {
            size = (size / 2).max(MIN_CHUNK_CHARS);
            continue;
        }
        return results.into_iter().collect();
    }
}

/// Lower-case hex SHA-256 of a file (streamed).
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    io::copy(&mut f, &mut hasher).with_context(|| format!("read {}", path.display()))?;
    Ok(hex::encode(hasher.finalize()))
}

/// Built-in pinned SHA-256 digests for default `Qdrant/bge-small-en-v1.5-onnx-Q` model files
/// and official Microsoft ONNX Runtime `v1.20.1` archives & shared libraries.
pub const DEFAULT_BGE_MODEL_SHA256: &str =
    "51f1bd0addd6e859e42c2c8021a5e5461385bb676a649f4b269aa445449f2431";

pub fn default_bge_file_sha256(filename: &str) -> Option<&'static str> {
    match filename {
        "model_optimized.onnx" => {
            Some("51f1bd0addd6e859e42c2c8021a5e5461385bb676a649f4b269aa445449f2431")
        }
        "tokenizer.json" => {
            Some("d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66")
        }
        "config.json" => Some("13582bcf2effc85b7bf3d3f5532e686bc1c9ce86bb009d10f0ec33cbe92299dd"),
        "special_tokens_map.json" => {
            Some("5d5b662e421ea9fac075174bb0688ee0d9431699900b90662acd44b2a350503a")
        }
        "tokenizer_config.json" => {
            Some("0b29c7bfc889e53b36d9dd3e686dd4300f6525110eaa98c76a5dafceb2029f53")
        }
        _ => None,
    }
}

/// Official SHA-256 of the downloaded ONNX Runtime `v1.20.1` release archive per platform slug.
pub fn default_ort_archive_sha256(slug: &str) -> Option<&'static str> {
    match slug {
        "osx-arm64" => Some("b678fc3c2354c771fea4fba420edeccfba205140088334df801e7fc40e83a57a"),
        "osx-x86_64" => Some("0f73006813af2a1a5d1723ed7dfb694fc629d15037124081bb61b7bf7d99fc78"),
        "linux-x64" => Some("67db4dc1561f1e3fd42e619575c82c601ef89849afc7ea85a003abbac1a1a105"),
        "linux-aarch64" => Some("ae4fedbdc8c18d688c01306b4b50c63de3445cdf2dbd720e01a2fa3810b8106a"),
        "win-x64" => Some("78d447051e48bd2e1e778bba378bec4ece11191c9e538cf7b2c4a4565e8f5581"),
        "win-arm64" => Some("21ded41cf725dec14bf138f891438afd06f5363fe8b2477049e7262bd7238ce2"),
        _ => None,
    }
}

/// Official SHA-256 of the extracted ONNX Runtime `v1.20.1` shared library per platform slug.
pub fn default_ort_lib_sha256(slug: &str) -> Option<&'static str> {
    match slug {
        "osx-arm64" => Some("530cdb5a0de774677d369a83ec8912b0242e9769acd12d34b61412ee6ae368ae"),
        "osx-x86_64" => Some("2d2306de2ea691044b0afa552d1b8ffb0e51baee3172d0988be587f0b68f27a0"),
        "linux-x64" => Some("a5faaf78a37590d3fe640f887620e74f6022d34550172b91ad2131bf0ad77d64"),
        "linux-aarch64" => Some("f8407a59e7e4c4dddf3b6e01198a24444aa66ac4ad93b4b4284b6e98d1f938b1"),
        "win-x64" => Some("4cb41e89b8bf30578e1dd95e9c40292d61974a4bfcd666409302c4f0c5aa8ce0"),
        "win-arm64" => Some("91225c3049c0b4d49c2c407298a1dd0e20032519af1efa30ee47c093c1f7eb9f"),
        _ => None,
    }
}

pub fn current_platform_ort_slug() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("osx-arm64"),
        ("macos", "x86_64") => Some("osx-x86_64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        ("windows", "x86_64") => Some("win-x64"),
        ("windows", "aarch64") => Some("win-arm64"),
        _ => None,
    }
}

/// Verify pinned checksums of the ONNX model, tokenizer, and ONNX Runtime library before `dlopen`/load.
/// Enforces explicit `[embedder] model_sha256` / `ort_sha256` when configured; otherwise enforces
/// Kiroku's built-in SHA-256 pins for the default BGE-small model (`model_optimized.onnx` +
/// `tokenizer.json`) and ORT `v1.20.1` library unless `KIROKU_ALLOW_UNVERIFIED_ONNX=1` is set.
pub fn verify_onnx_checksums(config: &ChronicleConfig) -> Result<()> {
    let model_dir = config.models_dir();
    let uses_default_bge_dir = model_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("bge-small-en-v1.5-onnx-Q"));
    let is_default_bge = uses_default_bge_dir
        || config
            .embedding_model
            .eq_ignore_ascii_case(crate::config::DEFAULT_EMBEDDING_MODEL);

    let default_model_pin = if !config.allow_unverified_onnx && is_default_bge {
        Some(DEFAULT_BGE_MODEL_SHA256)
    } else {
        None
    };
    // Verify tokenizer.json when using the default BGE directory without an explicit custom model pin.
    let explicit_model_pin = config
        .embedding_model_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let default_tokenizer_pin =
        if !config.allow_unverified_onnx && is_default_bge && explicit_model_pin.is_none() {
            default_bge_file_sha256("tokenizer.json")
        } else {
            None
        };
    let default_ort_pin = if !config.allow_unverified_onnx {
        current_platform_ort_slug().and_then(default_ort_lib_sha256)
    } else {
        None
    };

    let model_expected = explicit_model_pin.or(default_model_pin);
    let ort_expected = config
        .ort_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(default_ort_pin);

    let checks = [
        (
            "model_sha256",
            model_expected,
            model_dir.join("model_optimized.onnx"),
        ),
        (
            "tokenizer_sha256",
            default_tokenizer_pin,
            model_dir.join("tokenizer.json"),
        ),
        ("ort_sha256", ort_expected, config.ort_dylib_path()),
    ];
    for (key, expected, path) in checks {
        let Some(expected) = expected else {
            continue;
        };
        let actual = sha256_file(&path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(anyhow!(
                "[embedder] {key} mismatch for {}: expected {expected}, actual {actual} (set explicit [embedder] {key} or KIROKU_ALLOW_UNVERIFIED_ONNX=1 for custom binaries)",
                path.display()
            ));
        }
    }
    Ok(())
}

pub trait Embedder: Send + Sync {
    fn model_name(&self) -> &str;
    fn dims(&self) -> usize;
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
    /// Embed a single document/record WITHOUT any retrieval query prefix.
    fn embed_document(&self, text: &str) -> Result<Vec<f32>> {
        let mut res = self.embed_documents(&[text.to_string()])?;
        res.pop().ok_or_else(|| anyhow!("empty embedding output"))
    }
    /// Embed a search query (may prepend model-specific retrieval instruction prefix, e.g. BGE).
    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        self.embed_document(text)
    }
}

pub fn encode_vector(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &f in vec {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub fn decode_vector_into(blob: &[u8], dims: usize, dst: &mut Vec<f32>) -> bool {
    if blob.len() != dims * 4 {
        return false;
    }
    dst.reserve(dims);
    for chunk in blob.chunks_exact(4) {
        dst.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    true
}

/// Symmetric per-vector int8 quantization of a little-endian `f32` vector blob directly into
/// a contiguous `i8` slab + per-row `f32` dequant scale (`max_abs / 127.0`), with zero temporary
/// heap allocation. Keeps SQLite ground-truth `f32` untouched while cutting RAM & DRAM bandwidth 4x.
pub fn decode_vector_into_i8(
    blob: &[u8],
    dims: usize,
    dst: &mut Vec<i8>,
    scales: &mut Vec<f32>,
) -> bool {
    if blob.len() != dims * 4 {
        return false;
    }
    let mut max_abs = 0.0f32;
    for chunk in blob.chunks_exact(4) {
        let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !v.is_finite() {
            return false;
        }
        let a = v.abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    let scale = if max_abs > 0.0 { max_abs / 127.0 } else { 1.0 };
    let inv = 1.0 / scale;
    dst.reserve(dims);
    for chunk in blob.chunks_exact(4) {
        let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        dst.push((v * inv).round().clamp(-127.0, 127.0) as i8);
    }
    scales.push(scale);
    true
}

/// Quantize a query `f32` slice into symmetric `i8` + dequant scale for integer SIMD dot products.
pub fn quantize_f32_to_i8(vec: &[f32]) -> (Vec<i8>, f32) {
    let mut max_abs = 0.0f32;
    for &v in vec {
        if v.is_finite() {
            let a = v.abs();
            if a > max_abs {
                max_abs = a;
            }
        }
    }
    let scale = if max_abs > 0.0 { max_abs / 127.0 } else { 1.0 };
    let inv = 1.0 / scale;
    let mut out = Vec::with_capacity(vec.len());
    for &v in vec {
        let q = if v.is_finite() {
            (v * inv).round().clamp(-127.0, 127.0) as i8
        } else {
            0
        };
        out.push(q);
    }
    (out, scale)
}

/// Deterministic SHA-256 hashed n-gram embedder (zero external assets, for tests/fallback).
pub struct HashEmbedder {
    model: String,
    dims: usize,
}

impl HashEmbedder {
    pub fn new(dims: usize) -> Self {
        Self {
            model: format!("hash-{dims}"),
            dims,
        }
    }

    fn embed_one(&self, text: &str) -> Vec<f32> {
        static TOK_RE: OnceLock<Regex> = OnceLock::new();
        let re = TOK_RE.get_or_init(|| Regex::new(r"[a-z0-9_]+").expect("valid regex"));
        let lower = text.to_lowercase();
        let mut v = vec![0.0f32; self.dims];
        for m in re.find_iter(&lower) {
            let tok = m.as_str();
            let digest = Sha256::digest(tok.as_bytes());
            let idx = (u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) as usize)
                % self.dims;
            let sign = if digest[4] % 2 == 0 { 1.0f32 } else { -1.0f32 };
            v[idx] += sign;
            if tok.len() >= 4 {
                let bytes = tok.as_bytes();
                for w in bytes.windows(3) {
                    let mut h = Sha256::new();
                    h.update(b"3g:");
                    h.update(w);
                    let d = h.finalize();
                    let g_idx = (u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize) % self.dims;
                    v[g_idx] += 0.35;
                }
            }
        }
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            for x in &mut v {
                *x /= norm;
            }
        }
        v
    }
}

impl Embedder for HashEmbedder {
    fn model_name(&self) -> &str {
        &self.model
    }
    fn dims(&self) -> usize {
        self.dims
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|t| self.embed_one(t)).collect())
    }
}

/// Optional local OpenAI-compatible HTTP embedder (e.g., `llama-server`, Ollama, LM Studio).
///
/// Results are matched to inputs by the response `index` field, the vector count and size are
/// checked, one `ureq::Agent` (connection pool) is reused, and transient failures (connect errors,
/// 429, 5xx) are retried with exponential backoff. An "input too large" rejection is never retried:
/// it surfaces as `EmbedErrorKind::TooLarge` so callers can re-chunk.
pub struct HttpOpenAiEmbedder {
    model_name: String,
    endpoint_url: String,
    api_key: Option<String>,
    configured_dims: Option<usize>,
    detected_dims: OnceLock<usize>,
    prefixes: EmbedPrefixes,
    agent: ureq::Agent,
}

impl HttpOpenAiEmbedder {
    /// `dims: None` detects the vector size from the first response.
    pub fn new(
        model_name: String,
        endpoint_url: String,
        api_key: Option<String>,
        dims: Option<usize>,
    ) -> Self {
        let prefixes = EmbedPrefixes::resolve(&model_name, None, None);
        Self {
            model_name,
            endpoint_url,
            api_key,
            configured_dims: dims,
            detected_dims: OnceLock::new(),
            prefixes,
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(5))
                .timeout_read(Duration::from_secs(30))
                .build(),
        }
    }

    pub fn with_prefixes(mut self, prefixes: EmbedPrefixes) -> Self {
        self.prefixes = prefixes;
        self
    }

    fn post_batch(&self, inputs: &[String]) -> Result<Value> {
        let body = json!({
            "model": self.model_name,
            "input": inputs,
        });
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let mut req = self
                .agent
                .post(&self.endpoint_url)
                .set("Content-Type", "application/json");
            if let Some(ref key) = self.api_key
                && !key.trim().is_empty()
            {
                req = req.set("Authorization", &format!("Bearer {}", key.trim()));
            }
            // (message, retryable, fatal once retries are exhausted)
            let (msg, retryable, fatal) = match req.send_json(body.clone()) {
                Ok(resp) => {
                    return resp
                        .into_json()
                        .map_err(|e| anyhow!("HTTP embedder invalid JSON: {e}"));
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let text = resp.into_string().unwrap_or_default();
                    let snippet: String = text.chars().take(300).collect();
                    if is_too_large_response(code, &text) {
                        return Err(embed_err(
                            EmbedErrorKind::TooLarge,
                            format!(
                                "HTTP embedder rejected input as too large ({}, HTTP {code}): {snippet}",
                                self.endpoint_url
                            ),
                        ));
                    }
                    (
                        format!(
                            "HTTP embedder request failed ({}): HTTP {code}: {snippet}",
                            self.endpoint_url
                        ),
                        code == 429 || code >= 500,
                        matches!(code, 429 | 502 | 503 | 504),
                    )
                }
                Err(e) => (
                    format!("HTTP embedder request failed ({}): {e}", self.endpoint_url),
                    true,
                    true,
                ),
            };
            if retryable && attempt < HTTP_MAX_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(HTTP_RETRY_BASE_MS << (attempt - 1)));
                continue;
            }
            return Err(if fatal {
                embed_err(EmbedErrorKind::Fatal, msg)
            } else {
                anyhow!(msg)
            });
        }
    }

    fn check_dims(&self, got: usize) -> Result<()> {
        let (expected, source) = match self.configured_dims {
            Some(d) => (d, "[embedder].dims is"),
            None => (
                *self.detected_dims.get_or_init(|| got),
                "earlier responses had",
            ),
        };
        if got != expected {
            return Err(embed_err(
                EmbedErrorKind::Fatal,
                format!(
                    "HTTP embedder model '{}' returned a {got}-dim vector but {source} {expected}; refusing to mix vector sizes under one model name (fix [embedder].dims or use a new model name)",
                    self.model_name
                ),
            ));
        }
        Ok(())
    }

    fn parse_response(&self, resp: &Value, expected: usize) -> Result<Vec<Vec<f32>>> {
        let data = resp["data"]
            .as_array()
            .ok_or_else(|| anyhow!("HTTP embedder missing 'data' array"))?;
        if data.len() != expected {
            return Err(anyhow!(
                "HTTP embedder returned {} embeddings for {expected} inputs",
                data.len()
            ));
        }
        let mut slots: Vec<Option<Vec<f32>>> = vec![None; expected];
        for (pos, item) in data.iter().enumerate() {
            let ix = match item.get("index") {
                None | Some(Value::Null) => pos,
                Some(v) => v
                    .as_u64()
                    .map(|i| i as usize)
                    .ok_or_else(|| anyhow!("HTTP embedder item has a non-integer 'index': {v}"))?,
            };
            if ix >= expected || slots[ix].is_some() {
                return Err(anyhow!(
                    "HTTP embedder returned an out-of-range or duplicate 'index' {ix} for {expected} inputs"
                ));
            }
            let arr = item["embedding"]
                .as_array()
                .ok_or_else(|| anyhow!("HTTP embedder item missing 'embedding'"))?;
            let mut v = arr
                .iter()
                .map(|x| x.as_f64().map(|f| f as f32))
                .collect::<Option<Vec<f32>>>()
                .ok_or_else(|| anyhow!("HTTP embedder returned a non-numeric embedding value"))?;
            if v.is_empty() {
                return Err(anyhow!("HTTP embedder returned an empty embedding"));
            }
            self.check_dims(v.len())?;
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                let inv = 1.0 / norm;
                for x in &mut v {
                    *x *= inv;
                }
            }
            slots[ix] = Some(v);
        }
        slots
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| anyhow!("HTTP embedder response is missing an 'index'"))
    }

    fn embed_raw(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(HTTP_MAX_BATCH) {
            let resp = self.post_batch(chunk)?;
            out.extend(self.parse_response(&resp, chunk.len())?);
        }
        Ok(out)
    }
}

/// llama-server answers an over-long input with HTTP 500 "input is too large to process"; Ollama and
/// OpenAI-style servers use 400/413 with "context length" / "too long" wording.
fn is_too_large_response(code: u16, body: &str) -> bool {
    if code == 413 {
        return true;
    }
    if !matches!(code, 400 | 422 | 500) {
        return false;
    }
    let b = body.to_lowercase();
    [
        "too large",
        "too long",
        "context length",
        "context size",
        "maximum context",
        "exceeds",
    ]
    .iter()
    .any(|p| b.contains(p))
}

impl Embedder for HttpOpenAiEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Configured dims, else the size detected from the first response (0 until then).
    fn dims(&self) -> usize {
        self.configured_dims
            .or_else(|| self.detected_dims.get().copied())
            .unwrap_or(0)
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if self.prefixes.doc.is_empty() {
            self.embed_raw(texts)
        } else {
            self.embed_raw(&with_prefix(&self.prefixes.doc, texts))
        }
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let mut res = self.embed_raw(&[format!("{}{text}", self.prefixes.query)])?;
        res.pop().ok_or_else(|| anyhow!("empty embedding output"))
    }
}

/// Native ONNX BGE-small-en-v1.5 embedder with lazy session load & CLS pooling.
pub struct OnnxBgeEmbedder {
    model_name: String,
    model_dir: PathBuf,
    dylib_path: PathBuf,
    dims: usize,
    prefixes: EmbedPrefixes,
    inner: OnceLock<Result<Mutex<OnnxInner>, String>>,
}

struct OnnxInner {
    session: Session,
    tokenizer: Tokenizer,
}

impl OnnxBgeEmbedder {
    pub fn new(model_name: String, model_dir: PathBuf, dylib_path: PathBuf) -> Self {
        let prefixes = EmbedPrefixes::resolve(&model_name, None, None);
        Self {
            model_name,
            model_dir,
            dylib_path,
            dims: 384,
            prefixes,
            inner: OnceLock::new(),
        }
    }

    pub fn with_prefixes(mut self, prefixes: EmbedPrefixes) -> Self {
        self.prefixes = prefixes;
        self
    }

    pub fn assets_present(model_dir: &PathBuf, dylib_path: &PathBuf) -> bool {
        model_dir.join("model_optimized.onnx").is_file()
            && model_dir.join("tokenizer.json").is_file()
            && dylib_path.is_file()
    }

    fn get_or_init(&self) -> Result<&Mutex<OnnxInner>> {
        let res = self.inner.get_or_init(|| {
            Self::init_inner(&self.model_dir, &self.dylib_path)
                .map(Mutex::new)
                .map_err(|e| format!("{e:#}"))
        });
        match res {
            Ok(m) => Ok(m),
            Err(msg) => Err(anyhow!("{msg}")),
        }
    }

    fn init_inner(model_dir: &PathBuf, dylib_path: &PathBuf) -> Result<OnnxInner> {
        static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
        let ort_res = ORT_ENV.get_or_init(|| {
            if !dylib_path.exists() {
                return Err(format!(
                    "ONNXRuntime library not found at {} (run `kiroku init` to download)",
                    dylib_path.display()
                ));
            }
            let builder =
                ort::init_from(dylib_path).map_err(|e| format!("ort::init_from failed: {e}"))?;
            builder
                .build()
                .map_err(|e| format!("ort env build failed: {e}"))
        });
        let env = match ort_res {
            Ok(e) => e,
            Err(msg) => return Err(anyhow!("{msg}")),
        };

        let onnx_path = model_dir.join("model_optimized.onnx");
        let tok_path = model_dir.join("tokenizer.json");
        if !onnx_path.exists() {
            return Err(anyhow!(
                "ONNX model not found at {} (run `kiroku init` to download)",
                onnx_path.display()
            ));
        }
        if !tok_path.exists() {
            return Err(anyhow!(
                "Tokenizer not found at {} (run `kiroku init` to download)",
                tok_path.display()
            ));
        }

        let session = Session::builder(env)
            .map_err(|e| anyhow!("Session::builder: {e}"))?
            .with_intra_threads(2)
            .map_err(|e| anyhow!("with_intra_threads: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow!("with_inter_threads: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("with_memory_pattern: {e}"))?
            .commit_from_file(&onnx_path)
            .map_err(|e| anyhow!("load ONNX model {}: {e}", onnx_path.display()))?;

        let mut tokenizer = Tokenizer::from_file(&tok_path)
            .map_err(|e| anyhow!("load tokenizer {}: {e}", tok_path.display()))?;
        let _ = tokenizer.with_truncation(Some(TruncationParams {
            max_length: 512,
            ..Default::default()
        }));
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            ..Default::default()
        }));

        Ok(OnnxInner { session, tokenizer })
    }

    fn embed_raw(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        // Missing/unloadable assets affect every input alike: report them as fatal.
        let mut guard = self
            .get_or_init()
            .map_err(|e| embed_err(EmbedErrorKind::Fatal, format!("{e:#}")))?
            .lock()
            .map_err(|_| embed_err(EmbedErrorKind::Fatal, "ONNX embedder lock poisoned".into()))?;
        let OnnxInner { session, tokenizer } = &mut *guard;

        let prepared: Vec<String> = texts
            .iter()
            .map(|t| {
                let s = t.trim();
                if s.is_empty() {
                    " ".to_string()
                } else {
                    s.chars().take(4000).collect()
                }
            })
            .collect();

        let mut all_vecs = Vec::with_capacity(prepared.len());
        // Micro-batch at 8 to keep ONNX Runtime CPU arena RSS small (~4x lower peak RAM)
        // and avoid padding short turns out to 512 tokens due to distant long turns.
        for chunk in prepared.chunks(8) {
            let refs: Vec<&str> = chunk.iter().map(String::as_str).collect();
            let encodings = tokenizer
                .encode_batch(refs, true)
                .map_err(|e| anyhow!("tokenize batch failed: {e}"))?;
            let batch_size = encodings.len();
            let seq_len = encodings.first().map(|e| e.len()).unwrap_or(0);
            if seq_len == 0 {
                for _ in 0..batch_size {
                    all_vecs.push(vec![0.0f32; self.dims]);
                }
                continue;
            }

            let mut input_ids = Vec::with_capacity(batch_size * seq_len);
            let mut attention_mask = Vec::with_capacity(batch_size * seq_len);
            let mut token_type_ids = Vec::with_capacity(batch_size * seq_len);
            for enc in &encodings {
                for &id in enc.get_ids() {
                    input_ids.push(id as i64);
                }
                for &m in enc.get_attention_mask() {
                    attention_mask.push(m as i64);
                }
                for &t in enc.get_type_ids() {
                    token_type_ids.push(t as i64);
                }
            }

            let shape = vec![batch_size, seq_len];
            let t_ids = Tensor::from_array((shape.clone(), input_ids))?;
            let t_mask = Tensor::from_array((shape.clone(), attention_mask))?;
            let t_type = Tensor::from_array((shape, token_type_ids))?;

            let outputs = session.run(ort::inputs![
                "input_ids" => t_ids,
                "attention_mask" => t_mask,
                "token_type_ids" => t_type,
            ])?;

            let (out_shape, out_data) = outputs[0].try_extract_tensor::<f32>()?;
            let hidden = if out_shape.len() == 3 {
                out_shape[2] as usize
            } else {
                self.dims
            };
            let stride = seq_len * hidden;
            for b in 0..batch_size {
                let base = b * stride;
                let cls_slice = &out_data[base..base + hidden];
                let norm: f32 = cls_slice.iter().map(|x| x * x).sum::<f32>().sqrt();
                let mut v = Vec::with_capacity(hidden);
                if norm > 0.0 {
                    let inv = 1.0 / norm;
                    for &x in cls_slice {
                        v.push(x * inv);
                    }
                } else {
                    v.extend_from_slice(cls_slice);
                }
                all_vecs.push(v);
            }
        }
        Ok(all_vecs)
    }
}

impl Embedder for OnnxBgeEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    fn dims(&self) -> usize {
        self.dims
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if self.prefixes.doc.is_empty() {
            self.embed_raw(texts)
        } else {
            self.embed_raw(&with_prefix(&self.prefixes.doc, texts))
        }
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let mut res = self.embed_raw(&[format!("{}{text}", self.prefixes.query)])?;
        res.pop().ok_or_else(|| anyhow!("empty embedding output"))
    }
}

/// Construct the configured embedder.
/// If `backend == "onnx"` and local ONNX assets have not been downloaded yet (or a pinned
/// `model_sha256` / `ort_sha256` does not match), returns `None` so the store gracefully runs in
/// **FTS-only degraded mode** (writes & FTS search never fail!).
pub fn create_embedder(config: &ChronicleConfig) -> Option<Box<dyn Embedder>> {
    match config.embedding_backend.trim().to_lowercase().as_str() {
        "none" | "disabled" => None,
        "hash" => Some(Box::new(HashEmbedder::new(
            config.embedding_dims.unwrap_or(128),
        ))),
        "http" | "openai" => {
            let url = config.embedding_http_url.clone()?;
            Some(Box::new(
                HttpOpenAiEmbedder::new(
                    config.embedding_model.clone(),
                    url,
                    config.embedding_http_api_key.clone(),
                    config.embedding_dims,
                )
                .with_prefixes(EmbedPrefixes::from_config(config)),
            ))
        }
        _ => {
            let mdir = config.models_dir();
            let dylib = config.ort_dylib_path();
            if !OnnxBgeEmbedder::assets_present(&mdir, &dylib) {
                return None;
            }
            if let Err(e) = verify_onnx_checksums(config) {
                eprintln!(
                    "[kiroku] WARNING: {e:#}; refusing to load the ONNX embedder (FTS-only degraded mode)."
                );
                return None;
            }
            Some(Box::new(
                OnnxBgeEmbedder::new(config.embedding_model.clone(), mdir, dylib)
                    .with_prefixes(EmbedPrefixes::from_config(config)),
            ))
        }
    }
}
