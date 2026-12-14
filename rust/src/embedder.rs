//! Local embedding backends:
//! - `OnnxBgeEmbedder`: native zero-cloud ONNX `bge-small-en-v1.5` (`ort` + `tokenizers`) with graceful FTS-only degradation
//! - `HttpOpenAiEmbedder`: optional local OpenAI-compatible HTTP endpoint (`llama-server`, Ollama, LM Studio)
//! - `HashEmbedder`: deterministic zero-dependency SHA-256 n-gram embedder (for unit tests)

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Result, anyhow};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

use crate::config::ChronicleConfig;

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
pub struct HttpOpenAiEmbedder {
    model_name: String,
    endpoint_url: String,
    api_key: Option<String>,
    dims: usize,
}

impl HttpOpenAiEmbedder {
    pub fn new(
        model_name: String,
        endpoint_url: String,
        api_key: Option<String>,
        dims: usize,
    ) -> Self {
        Self {
            model_name,
            endpoint_url,
            api_key,
            dims,
        }
    }
}

impl Embedder for HttpOpenAiEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    fn dims(&self) -> usize {
        self.dims
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(30))
            .build();
        let mut out = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(32) {
            let mut req = agent
                .post(&self.endpoint_url)
                .set("Content-Type", "application/json");
            if let Some(ref key) = self.api_key
                && !key.trim().is_empty()
            {
                req = req.set("Authorization", &format!("Bearer {}", key.trim()));
            }
            let body = json!({
                "model": self.model_name,
                "input": chunk,
            });
            let resp: Value = req
                .send_json(body)
                .map_err(|e| anyhow!("HTTP embedder request failed ({}): {e}", self.endpoint_url))?
                .into_json()
                .map_err(|e| anyhow!("HTTP embedder invalid JSON: {e}"))?;
            let data = resp["data"]
                .as_array()
                .ok_or_else(|| anyhow!("HTTP embedder missing 'data' array"))?;
            for item in data {
                let arr = item["embedding"]
                    .as_array()
                    .ok_or_else(|| anyhow!("HTTP embedder item missing 'embedding'"))?;
                let mut v: Vec<f32> = arr
                    .iter()
                    .map(|x| x.as_f64().unwrap_or(0.0) as f32)
                    .collect();
                let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                if norm > 0.0 {
                    let inv = 1.0 / norm;
                    for x in &mut v {
                        *x *= inv;
                    }
                }
                out.push(v);
            }
        }
        Ok(out)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let prefixed = if self.model_name.to_lowercase().contains("bge-") {
            format!("Represent this sentence for searching relevant passages: {text}")
        } else {
            text.to_string()
        };
        self.embed_document(&prefixed)
    }
}

/// Native ONNX BGE-small-en-v1.5 embedder with lazy session load & CLS pooling.
pub struct OnnxBgeEmbedder {
    model_name: String,
    model_dir: PathBuf,
    dylib_path: PathBuf,
    dims: usize,
    inner: OnceLock<Result<Mutex<OnnxInner>, String>>,
}

struct OnnxInner {
    session: Session,
    tokenizer: Tokenizer,
}

impl OnnxBgeEmbedder {
    pub fn new(model_name: String, model_dir: PathBuf, dylib_path: PathBuf) -> Self {
        Self {
            model_name,
            model_dir,
            dylib_path,
            dims: 384,
            inner: OnceLock::new(),
        }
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
}

impl Embedder for OnnxBgeEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    fn dims(&self) -> usize {
        self.dims
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut guard = self
            .get_or_init()?
            .lock()
            .map_err(|_| anyhow!("ONNX embedder lock poisoned"))?;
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

    fn embed_query(&self, text: &str) -> Result<Vec<f32>> {
        let prefixed = if self.model_name.to_lowercase().contains("bge-") {
            format!("Represent this sentence for searching relevant passages: {text}")
        } else {
            text.to_string()
        };
        let mut res = self.embed_documents(&[prefixed])?;
        res.pop().ok_or_else(|| anyhow!("empty embedding output"))
    }
}

/// Construct the configured embedder.
/// If `backend == "onnx"` and local ONNX assets have not been downloaded yet, returns `None`
/// so the store gracefully runs in **FTS-only degraded mode** (writes & FTS search never fail!).
pub fn create_embedder(config: &ChronicleConfig) -> Option<Box<dyn Embedder>> {
    match config.embedding_backend.trim().to_lowercase().as_str() {
        "none" | "disabled" => None,
        "hash" => Some(Box::new(HashEmbedder::new(
            config.embedding_dims.unwrap_or(128),
        ))),
        "http" | "openai" => {
            let url = config.embedding_http_url.clone()?;
            Some(Box::new(HttpOpenAiEmbedder::new(
                config.embedding_model.clone(),
                url,
                config.embedding_http_api_key.clone(),
                config.embedding_dims.unwrap_or(384),
            )))
        }
        _ => {
            let mdir = config.models_dir();
            let dylib = config.ort_dylib_path();
            if !OnnxBgeEmbedder::assets_present(&mdir, &dylib) {
                return None;
            }
            Some(Box::new(OnnxBgeEmbedder::new(
                config.embedding_model.clone(),
                mdir,
                dylib,
            )))
        }
    }
}
