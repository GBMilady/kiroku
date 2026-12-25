//! Local embedding backends:
//! - `OnnxEmbedder` (alias `OnnxBgeEmbedder`): native zero-cloud ONNX embedder (`ort` + `tokenizers`)
//!   supporting Kiroku's curated MIT/Apache-2.0 model catalog (`fast`, `balanced`, `multilingual`, `heavy`)
//!   with pinned SHA-256 verification, MRL truncation, length-sorted micro-batches, and graceful FTS-only degradation
//! - `HttpOpenAiEmbedder`: optional local OpenAI-compatible HTTP endpoint (`llama-server`, Ollama, LM Studio)
//! - `HashEmbedder`: deterministic zero-dependency SHA-256 n-gram embedder (for unit tests)
//!
//! Long items are embedded as several overlapping chunks (`chunk_text`), each repeating the item's
//! short header; search scores an item by its best chunk.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use ort::environment::Environment;
use ort::ep::{self, ExecutionProvider as _, ExecutionProviderDispatch};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::TensorRef;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokenizers::{Tokenizer, TruncationParams};

use crate::config::ChronicleConfig;
pub use crate::config::normalize_execution_provider;

/// Metadata for a configurable ONNX Runtime execution provider across macOS, Linux, and Windows.
#[derive(Debug, Clone, Copy)]
pub struct ExecutionProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub ort_name: &'static str,
    pub accelerator_kind: &'static str,
    pub os_targets: &'static [&'static str],
    pub install_hint: &'static str,
}

/// Canonical cross-platform execution provider catalog surfaced in `kiroku hardware`,
/// `kiroku doctor`, `config.toml` (`[embedder] execution_provider`), and Chronicle UI (`#33`).
pub const EXECUTION_PROVIDER_CATALOG: &[ExecutionProviderSpec] = &[
    ExecutionProviderSpec {
        id: "cpu",
        label: "CPU (Default — Portable INT8)",
        ort_name: "CPUExecutionProvider",
        accelerator_kind: "cpu",
        os_targets: &["macos", "linux", "windows"],
        install_hint: "Always available in every ONNX Runtime build.",
    },
    ExecutionProviderSpec {
        id: "auto",
        label: "Auto (Best Available Accelerator)",
        ort_name: "auto",
        accelerator_kind: "auto",
        os_targets: &["macos", "linux", "windows"],
        install_hint: "Selects the highest-priority hardware EP compiled into the loaded ONNX Runtime binary and falls back safely to CPU.",
    },
    ExecutionProviderSpec {
        id: "coreml",
        label: "CoreML (Apple GPU + Neural Engine)",
        ort_name: "CoreMLExecutionProvider",
        accelerator_kind: "gpu_npu",
        os_targets: &["macos"],
        install_hint: "Included in standard macOS ONNX Runtime builds (V2 & legacy V1 API). Best for FP16/FP32 models; built-in INT8 dynamic-shape models are usually faster on CPU.",
    },
    ExecutionProviderSpec {
        id: "coreml-gpu",
        label: "CoreML GPU (Apple Metal)",
        ort_name: "CoreMLExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["macos"],
        install_hint: "Included in standard macOS ONNX Runtime builds (targets CPUAndGPU). Best for FP16/FP32 models; built-in INT8 dynamic-shape models are usually faster on CPU.",
    },
    ExecutionProviderSpec {
        id: "coreml-ane",
        label: "CoreML Neural Engine (Apple ANE)",
        ort_name: "CoreMLExecutionProvider",
        accelerator_kind: "npu",
        os_targets: &["macos"],
        install_hint: "Included in standard macOS ONNX Runtime builds (targets ANE). Best for FP16/FP32 models; built-in INT8 dynamic-shape models are usually faster on CPU.",
    },
    ExecutionProviderSpec {
        id: "cuda",
        label: "NVIDIA CUDA GPU",
        ort_name: "CUDAExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["linux", "windows"],
        install_hint: "Install onnxruntime-gpu (CUDA 12 + cuDNN) and point ORT_DYLIB_PATH to its libonnxruntime shared library.",
    },
    ExecutionProviderSpec {
        id: "tensorrt",
        label: "NVIDIA TensorRT",
        ort_name: "TensorrtExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["linux", "windows"],
        install_hint: "Install onnxruntime-gpu with TensorRT runtime libraries and set ORT_DYLIB_PATH.",
    },
    ExecutionProviderSpec {
        id: "rocm",
        label: "AMD ROCm GPU",
        ort_name: "ROCMExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["linux"],
        install_hint: "Install onnxruntime-rocm (matching your ROCm version) and point ORT_DYLIB_PATH to libonnxruntime.so.",
    },
    ExecutionProviderSpec {
        id: "migraphx",
        label: "AMD MIGraphX",
        ort_name: "MIGraphXExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["linux"],
        install_hint: "Install an ONNX Runtime build with MIGraphX EP enabled and set ORT_DYLIB_PATH.",
    },
    ExecutionProviderSpec {
        id: "directml",
        label: "DirectML GPU (DirectX 12 — NVIDIA / AMD / Intel)",
        ort_name: "DmlExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["windows"],
        install_hint: "Install Microsoft.ML.OnnxRuntime.DirectML and point ORT_DYLIB_PATH to its onnxruntime.dll.",
    },
    ExecutionProviderSpec {
        id: "directml-npu",
        label: "DirectML NPU (Windows Copilot+ / Core Ultra / Ryzen AI)",
        ort_name: "DmlExecutionProvider",
        accelerator_kind: "npu",
        os_targets: &["windows"],
        install_hint: "Install Microsoft.ML.OnnxRuntime.DirectML (1.19+) with NPU driver support and set ORT_DYLIB_PATH.",
    },
    ExecutionProviderSpec {
        id: "openvino",
        label: "Intel OpenVINO (CPU / Arc GPU / Core Ultra NPU)",
        ort_name: "OpenVINOExecutionProvider",
        accelerator_kind: "gpu_npu",
        os_targets: &["linux", "windows"],
        install_hint: "Install onnxruntime-openvino and point ORT_DYLIB_PATH to its libonnxruntime library.",
    },
    ExecutionProviderSpec {
        id: "qnn",
        label: "Qualcomm QNN (Snapdragon X Hexagon NPU)",
        ort_name: "QNNExecutionProvider",
        accelerator_kind: "npu",
        os_targets: &["windows", "linux"],
        install_hint: "Install Microsoft.ML.OnnxRuntime.QNN / onnxruntime-qnn and set ORT_DYLIB_PATH.",
    },
    ExecutionProviderSpec {
        id: "onednn",
        label: "Intel oneDNN (CPU AVX-512 / AMX)",
        ort_name: "DnnlExecutionProvider",
        accelerator_kind: "cpu",
        os_targets: &["linux", "windows"],
        install_hint: "Requires an ONNX Runtime build compiled with oneDNN/DNNL EP.",
    },
    ExecutionProviderSpec {
        id: "acl",
        label: "ARM Compute Library (ACL)",
        ort_name: "ACLExecutionProvider",
        accelerator_kind: "cpu",
        os_targets: &["linux"],
        install_hint: "Requires an ARM64 Linux ONNX Runtime build compiled with ACL EP.",
    },
    ExecutionProviderSpec {
        id: "xnnpack",
        label: "XNNPACK (Fast SIMD CPU)",
        ort_name: "XnnpackExecutionProvider",
        accelerator_kind: "cpu",
        os_targets: &["macos", "linux", "windows"],
        install_hint: "Requires an ONNX Runtime build compiled with XNNPACK EP.",
    },
    ExecutionProviderSpec {
        id: "webgpu",
        label: "WebGPU (Cross-Platform GPU)",
        ort_name: "WebGpuExecutionProvider",
        accelerator_kind: "gpu",
        os_targets: &["macos", "linux", "windows"],
        install_hint: "Requires an ONNX Runtime build compiled with WebGPU EP (1.20+ preview).",
    },
];

fn get_or_init_ort_env(dylib_path: &Path) -> Result<&'static Environment> {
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
    match ort_res {
        Ok(e) => Ok(e),
        Err(msg) => Err(anyhow!("{msg}")),
    }
}

/// Query the live dynamically-loaded ONNX Runtime shared library for every execution provider
/// compiled into it (`GetAvailableProviders`). Returns an empty Vec if ORT is not installed.
pub fn probe_ort_available_providers(dylib_path: &Path) -> Vec<String> {
    if !dylib_path.is_file() || get_or_init_ort_env(dylib_path).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let checks: [(&str, bool); 13] = [
        (
            "CPUExecutionProvider",
            ep::CPU::is_available().unwrap_or(true),
        ),
        (
            "CoreMLExecutionProvider",
            ep::CoreML::is_available().unwrap_or(false),
        ),
        (
            "CUDAExecutionProvider",
            ep::CUDA::is_available().unwrap_or(false),
        ),
        (
            "TensorrtExecutionProvider",
            ep::TensorRT::is_available().unwrap_or(false),
        ),
        (
            "ROCMExecutionProvider",
            ep::ROCm::is_available().unwrap_or(false),
        ),
        (
            "MIGraphXExecutionProvider",
            ep::MIGraphX::is_available().unwrap_or(false),
        ),
        (
            "DmlExecutionProvider",
            ep::DirectML::is_available().unwrap_or(false),
        ),
        (
            "OpenVINOExecutionProvider",
            ep::OpenVINO::is_available().unwrap_or(false),
        ),
        (
            "QNNExecutionProvider",
            ep::QNN::is_available().unwrap_or(false),
        ),
        (
            "DnnlExecutionProvider",
            ep::OneDNN::is_available().unwrap_or(false),
        ),
        (
            "ACLExecutionProvider",
            ep::ACL::is_available().unwrap_or(false),
        ),
        (
            "XnnpackExecutionProvider",
            ep::XNNPACK::is_available().unwrap_or(false),
        ),
        (
            "WebGpuExecutionProvider",
            ep::WebGPU::is_available().unwrap_or(false),
        ),
    ];
    for (name, avail) in checks {
        if avail {
            out.push(name.to_string());
        }
    }
    out
}

/// Resolve `"auto"` to the highest-priority execution provider compiled into `ort_available`
/// for the given OS, falling back cleanly to `"cpu"`.
pub fn resolve_auto_execution_provider(os: &str, ort_available: &[String]) -> &'static str {
    let has = |ort_name: &str| ort_available.iter().any(|p| p == ort_name);
    let priority: &[(&str, &str)] = match os {
        // On macOS, CoreML EP is slower than CPU on Kiroku's built-in dynamic-shape INT8
        // transformer models (measured ~8x slower on M3 Pro due to MLProgram re-compilation &
        // INT8 graph partitioning), so `auto` stays on XNNPACK/CPU while `coreml` / `coreml-gpu`
        // / `coreml-ane` remain explicitly selectable for FP16/FP32 models.
        "macos" => &[("xnnpack", "XnnpackExecutionProvider")],
        "windows" => &[
            ("cuda", "CUDAExecutionProvider"),
            ("directml", "DmlExecutionProvider"),
            ("openvino", "OpenVINOExecutionProvider"),
            ("qnn", "QNNExecutionProvider"),
            ("xnnpack", "XnnpackExecutionProvider"),
        ],
        "linux" => &[
            ("cuda", "CUDAExecutionProvider"),
            ("rocm", "ROCMExecutionProvider"),
            ("openvino", "OpenVINOExecutionProvider"),
            ("qnn", "QNNExecutionProvider"),
            ("onednn", "DnnlExecutionProvider"),
            ("xnnpack", "XnnpackExecutionProvider"),
        ],
        _ => &[],
    };
    for &(id, ort_name) in priority {
        if has(ort_name) {
            return id;
        }
    }
    "cpu"
}

fn hardware_detected_for_ep(ep_id: &str, os: &str, arch: &str, gpu_hint: Option<&str>) -> bool {
    let hint_lc = gpu_hint.unwrap_or("").to_ascii_lowercase();
    match ep_id {
        "cpu" | "auto" | "xnnpack" => true,
        "coreml" | "coreml-gpu" => os == "macos",
        "coreml-ane" => os == "macos" && arch == "aarch64",
        "cuda" | "tensorrt" => {
            matches!(os, "linux" | "windows")
                && (hint_lc.contains("nvidia") || hint_lc.contains("cuda"))
        }
        "rocm" | "migraphx" => {
            os == "linux"
                && (hint_lc.contains("amd")
                    || hint_lc.contains("rocm")
                    || hint_lc.contains("radeon"))
        }
        "directml" => os == "windows",
        "directml-npu" => {
            os == "windows"
                && (hint_lc.contains("npu")
                    || hint_lc.contains("qualcomm")
                    || hint_lc.contains("snapdragon")
                    || hint_lc.contains("ryzen ai")
                    || hint_lc.contains("core ultra")
                    || arch == "aarch64")
        }
        "openvino" => {
            matches!(os, "linux" | "windows")
                && (arch == "x86_64" || hint_lc.contains("intel") || hint_lc.contains("arc"))
        }
        "qnn" => {
            matches!(os, "windows" | "linux")
                && (arch == "aarch64"
                    || hint_lc.contains("qualcomm")
                    || hint_lc.contains("snapdragon")
                    || hint_lc.contains("hexagon"))
        }
        "onednn" => matches!(os, "linux" | "windows") && arch == "x86_64",
        "acl" => os == "linux" && arch == "aarch64",
        "webgpu" => os == "macos" || os == "windows" || !hint_lc.is_empty(),
        _ => false,
    }
}

/// Build the structured, OS-filtered execution provider catalog JSON shared by `kiroku hardware`,
/// `kiroku doctor`, and Kiroku Desktop / Chronicle UI (`#33`).
pub fn build_execution_provider_catalog_json(
    os: &str,
    arch: &str,
    gpu_hint: Option<&str>,
    ort_available: &[String],
    configured_ep: &str,
    active_ep: Option<&str>,
) -> Value {
    let configured_norm = normalize_execution_provider(configured_ep);
    let auto_resolved = resolve_auto_execution_provider(os, ort_available);
    let mut providers = Vec::new();
    for spec in EXECUTION_PROVIDER_CATALOG {
        if !spec.os_targets.contains(&os) {
            continue;
        }
        let compiled_in_ort = if spec.id == "cpu" {
            true
        } else if spec.id == "auto" {
            !ort_available.is_empty()
        } else {
            ort_available.iter().any(|p| p == spec.ort_name)
        };
        let hw_detected = hardware_detected_for_ep(spec.id, os, arch, gpu_hint);
        let selectable = spec.id == "cpu" || spec.id == "auto" || compiled_in_ort;
        providers.push(json!({
            "id": spec.id,
            "label": spec.label,
            "ort_name": spec.ort_name,
            "accelerator_kind": spec.accelerator_kind,
            "os_targets": spec.os_targets,
            "hardware_detected": hw_detected,
            "compiled_in_ort": compiled_in_ort,
            "selectable": selectable,
            "install_hint": spec.install_hint,
        }));
    }
    json!({
        "os": os,
        "arch": arch,
        "configured": configured_norm,
        "auto_resolved": auto_resolved,
        "active": active_ep,
        "ort_available_providers": ort_available,
        "providers": providers,
    })
}

#[cfg(target_os = "macos")]
fn register_coreml_v1_legacy(
    dylib_path: &Path,
    builder: &mut ort::session::builder::SessionBuilder,
    target_ep: &str,
) -> Result<()> {
    use ort::AsPointer as _;
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt as _;

    // Verified against ORT 1.20.1 `coreml_provider_factory.h` / `CoreMLExecutionProvider(uint32_t)`:
    // bit 2 (0x004) = COREML_FLAG_ONLY_ENABLE_DEVICE_WITH_ANE
    // bit 4 (0x010) = COREML_FLAG_CREATE_MLPROGRAM
    // bit 5 (0x020) = COREML_FLAG_USE_CPU_AND_GPU
    const COREML_FLAG_ONLY_ENABLE_DEVICE_WITH_ANE: u32 = 0x004;
    const COREML_FLAG_CREATE_MLPROGRAM: u32 = 0x010;
    const COREML_FLAG_USE_CPU_AND_GPU: u32 = 0x020;

    let flags: u32 = match target_ep {
        "coreml" => COREML_FLAG_CREATE_MLPROGRAM,
        "coreml-gpu" => COREML_FLAG_CREATE_MLPROGRAM | COREML_FLAG_USE_CPU_AND_GPU,
        "coreml-ane" => COREML_FLAG_CREATE_MLPROGRAM | COREML_FLAG_ONLY_ENABLE_DEVICE_WITH_ANE,
        _ => return Err(anyhow!("not a CoreML provider: {target_ep}")),
    };

    let c_path = CString::new(dylib_path.as_os_str().as_bytes())
        .map_err(|e| anyhow!("invalid dylib path for CoreML V1 lookup: {e}"))?;
    let c_sym = CString::new("OrtSessionOptionsAppendExecutionProvider_CoreML").unwrap();

    // RTLD_NOLOAD grabs the handle ORT already opened (even if opened with RTLD_LOCAL)
    // without loading a second copy; remember to dlclose if non-null.
    let (handle, should_close) = unsafe {
        let h = libc::dlopen(c_path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD);
        if !h.is_null() {
            (h, true)
        } else {
            (libc::RTLD_DEFAULT, false)
        }
    };

    let sym = unsafe { libc::dlsym(handle, c_sym.as_ptr()) };
    if should_close {
        unsafe {
            libc::dlclose(handle);
        }
    }
    if sym.is_null() {
        return Err(anyhow!(
            "OrtSessionOptionsAppendExecutionProvider_CoreML symbol not found in {}",
            dylib_path.display()
        ));
    }

    type AppendCoreMlFn =
        unsafe extern "C" fn(*mut ort::sys::OrtSessionOptions, u32) -> ort::sys::OrtStatusPtr;
    let append_fn: AppendCoreMlFn = unsafe { std::mem::transmute(sym) };
    let status = unsafe { append_fn(builder.ptr_mut(), flags) };
    if !status.0.is_null() {
        let msg = unsafe {
            let api = ort::api();
            let ptr = (api.GetErrorMessage)(status.0);
            let s = if ptr.is_null() {
                "unknown CoreML V1 status error".to_string()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            };
            (api.ReleaseStatus)(status.0);
            s
        };
        return Err(anyhow!(
            "OrtSessionOptionsAppendExecutionProvider_CoreML({target_ep}) failed: {msg}"
        ));
    }
    Ok(())
}

fn build_ep_dispatch(ep_id: &str, device_id: i32) -> Option<ExecutionProviderDispatch> {
    let dev = device_id.max(0);
    match ep_id {
        "coreml" => Some(
            ep::CoreML::default()
                .with_compute_units(ep::coreml::ComputeUnits::All)
                .build(),
        ),
        "coreml-gpu" => Some(
            ep::CoreML::default()
                .with_compute_units(ep::coreml::ComputeUnits::CPUAndGPU)
                .build(),
        ),
        "coreml-ane" => Some(
            ep::CoreML::default()
                .with_compute_units(ep::coreml::ComputeUnits::CPUAndNeuralEngine)
                .build(),
        ),
        "cuda" => Some(ep::CUDA::default().with_device_id(dev).build()),
        "tensorrt" => Some(ep::TensorRT::default().with_device_id(dev).build()),
        "rocm" => Some(ep::ROCm::default().with_device_id(dev).build()),
        "migraphx" => Some(ep::MIGraphX::default().with_device_id(dev).build()),
        "directml" => Some(ep::DirectML::default().with_device_id(dev).build()),
        "directml-npu" => Some(
            ep::DirectML::default()
                .with_device_filter(ep::directml::DeviceFilter::Npu)
                .build(),
        ),
        "openvino" => Some(ep::OpenVINO::default().build()),
        "qnn" => Some(ep::QNN::default().with_device_id(dev).build()),
        "onednn" => Some(ep::OneDNN::default().build()),
        "acl" => Some(ep::ACL::default().build()),
        "xnnpack" => Some(ep::XNNPACK::default().build()),
        "webgpu" => Some(ep::WebGPU::default().with_device_id(dev).build()),
        _ => None,
    }
}

/// Retrieval instruction the English BGE v1.5 models expect on queries (never on documents).
pub const BGE_EN_QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
/// Query prefix expected by Snowflake Arctic Embed v2.0 models (never on documents).
pub const ARCTIC_QUERY_PREFIX: &str = "query: ";
/// Retrieval prefixes expected by Google EmbeddingGemma models (via HTTP / BYO ONNX).
pub const EMBEDDINGGEMMA_QUERY_PREFIX: &str = "task: search result | query: ";
pub const EMBEDDINGGEMMA_DOC_PREFIX: &str = "title: none | text: ";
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

/// Built-in query prefix for a model name when `[embedder] query_prefix` is unset.
/// - English BGE (`bge-{small,base,large}-en*`): BGE retrieval instruction
/// - Snowflake Arctic Embed (`snowflake-arctic-embed*`): `"query: "`
/// - EmbeddingGemma (`embeddinggemma*`): `"task: search result | query: "`
/// - `bge-m3`, `nomic-embed-text`, and every other model: `None` (set explicitly in config if desired).
pub fn default_query_prefix(model_name: &str) -> Option<&'static str> {
    let m = model_name.to_ascii_lowercase();
    if ["bge-small-en", "bge-base-en", "bge-large-en"]
        .iter()
        .any(|p| m.contains(p))
    {
        Some(BGE_EN_QUERY_PREFIX)
    } else if m.contains("snowflake-arctic-embed") || m == "multilingual" {
        Some(ARCTIC_QUERY_PREFIX)
    } else if m.contains("embeddinggemma") {
        Some(EMBEDDINGGEMMA_QUERY_PREFIX)
    } else {
        None
    }
}

/// Built-in document prefix for a model name when `[embedder] doc_prefix` is unset.
pub fn default_doc_prefix(model_name: &str) -> Option<&'static str> {
    let m = model_name.to_ascii_lowercase();
    if m.contains("embeddinggemma") {
        Some(EMBEDDINGGEMMA_DOC_PREFIX)
    } else {
        None
    }
}

/// Built-in semantic-search cosine floor for a model when `[embedder] min_similarity` is unset.
/// Cosine scales are model-specific (empirically calibrated on real multi-lineage Kiroku workloads):
/// - `hash-*`: `0.05`
/// - `bge-small-en*` / `bge-large-en*`: `0.62`
/// - `bge-base-en*`: `0.58` (wider pos/neg separation than `bge-small`)
/// - `snowflake-arctic-embed*`: `0.32` (preserves both English & CJK cross-lingual hits)
/// - `embeddinggemma*`: `0.38`
/// - `bge-m3` and every other model: `0.30`
pub fn default_min_similarity(model_name: &str) -> f32 {
    let m = model_name.to_ascii_lowercase();
    if m.starts_with("hash-") {
        0.05
    } else if m.contains("bge-base-en") || m == "balanced" {
        0.58
    } else if m.contains("bge-small-en") || m.contains("bge-large-en") || m == "fast" {
        0.62
    } else if m.contains("snowflake-arctic-embed") || m == "multilingual" {
        0.32
    } else if m.contains("embeddinggemma") {
        0.38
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
    /// Explicit values win (an explicit `""` disables); otherwise model defaults apply.
    pub fn resolve(model_name: &str, query: Option<&str>, doc: Option<&str>) -> Self {
        Self {
            query: query
                .map(str::to_string)
                .unwrap_or_else(|| default_query_prefix(model_name).unwrap_or("").to_string()),
            doc: doc
                .map(str::to_string)
                .unwrap_or_else(|| default_doc_prefix(model_name).unwrap_or("").to_string()),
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

/// Pooling strategy applied to an ONNX transformer's output hidden states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolingMode {
    /// Use token 0 (`[CLS]` / `<s>`) hidden state.
    Cls,
    /// Attention-mask weighted mean across all non-pad tokens.
    Mean,
    /// Attention-mask weighted mean followed by LayerNorm before MRL slicing & L2 normalization.
    MeanLayerNorm,
}

/// One supply-chain-pinned asset belonging to a built-in ONNX embedding preset.
#[derive(Debug, Clone, Copy)]
pub struct OnnxModelFile {
    /// Relative path inside the HuggingFace repository (`resolve/main/<remote_path>`).
    pub remote_path: &'static str,
    /// Flat filename saved under `<data_dir>/models/<dir_slug>/<local_name>`.
    pub local_name: &'static str,
    /// Pinned lowercase hex SHA-256 digest.
    pub sha256: &'static str,
}

/// Built-in, ungated, MIT/Apache-2.0 ONNX embedding model specification.
#[derive(Debug, Clone, Copy)]
pub struct OnnxModelSpec {
    /// Short preset tier name (`fast`, `balanced`, `multilingual`, `heavy`).
    pub preset: &'static str,
    /// Canonical model ID stored in SQLite `embeddings.model` & `config.toml`.
    pub model_id: &'static str,
    /// HuggingFace repository hosting the ungated quantized ONNX export.
    pub hf_repo: &'static str,
    /// Subdirectory under `<data_dir>/models/` (and `-full` release archives).
    pub dir_slug: &'static str,
    /// Local ONNX model filename inside `dir_slug`.
    pub onnx_local_name: &'static str,
    /// Upstream license identifier (all built-in presets are MIT or Apache-2.0).
    pub license: &'static str,
    /// Native output hidden dimension of the transformer.
    pub native_dims: usize,
    /// Recommended default output dimension (may use Matryoshka truncation, e.g. 256D for Arctic v2).
    pub default_dims: usize,
    /// Valid Matryoshka truncation dimensions (including `native_dims`).
    pub supported_mrl_dims: &'static [usize],
    /// Pooling strategy before optional MRL slicing & L2 normalization.
    pub pooling: PoolingMode,
    /// Tokenizer padding token ID (`0` for BERT `[PAD]`, `1` for XLM-R/Arctic `<pad>`).
    pub pad_id: u32,
    /// Tokenizer padding token string.
    pub pad_token: &'static str,
    /// Maximum context tokens supported by the underlying transformer.
    pub model_max_pos: usize,
    /// Default micro-batch size for CPU ONNX inference (balances speed vs attention scratchpad RSS).
    pub micro_batch_size: usize,
    /// Empirically calibrated default cosine threshold.
    pub min_similarity: f32,
    /// Approximate on-disk download size in MB.
    pub approx_disk_mb: u32,
    /// Approximate daemon peak RSS in MB at `t=2`, `max_length=512`.
    pub approx_daemon_rss_mb: u32,
    /// One-line human summary for hardware-probe recommendations.
    pub summary: &'static str,
    /// All pinned files downloaded by `kiroku init`.
    pub files: &'static [OnnxModelFile],
}

impl OnnxModelSpec {
    pub fn hf_file_url(&self, remote_path: &str) -> String {
        format!(
            "https://huggingface.co/{}/resolve/main/{remote_path}",
            self.hf_repo
        )
    }

    pub fn file_sha256(&self, local_name: &str) -> Option<&'static str> {
        self.files
            .iter()
            .find(|f| f.local_name == local_name)
            .map(|f| f.sha256)
    }

    pub fn onnx_sha256(&self) -> &'static str {
        self.file_sha256(self.onnx_local_name).unwrap_or("")
    }

    pub fn tokenizer_sha256(&self) -> &'static str {
        self.file_sha256("tokenizer.json").unwrap_or("")
    }

    /// Resolve effective output dims: honors `configured` only when it is in `supported_mrl_dims`,
    /// otherwise falls back to `default_dims` (preventing silent non-MRL truncation).
    pub fn resolve_dims(&self, configured: Option<usize>) -> usize {
        match configured {
            Some(d) if self.supported_mrl_dims.contains(&d) => d,
            _ => self.default_dims,
        }
    }

    /// Effective token truncation cap tied to `chunk_chars` to prevent O(L^2) CPU attention RSS spikes.
    pub fn effective_max_length(&self, chunk_chars: usize) -> usize {
        let needed = if chunk_chars <= DEFAULT_CHUNK_CHARS {
            512
        } else {
            chunk_chars.div_ceil(2).max(512)
        };
        needed.min(self.model_max_pos)
    }
}

const FAST_BGE_SMALL_FILES: &[OnnxModelFile] = &[
    OnnxModelFile {
        remote_path: "model_optimized.onnx",
        local_name: "model_optimized.onnx",
        sha256: "51f1bd0addd6e859e42c2c8021a5e5461385bb676a649f4b269aa445449f2431",
    },
    OnnxModelFile {
        remote_path: "tokenizer.json",
        local_name: "tokenizer.json",
        sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
    },
    OnnxModelFile {
        remote_path: "config.json",
        local_name: "config.json",
        sha256: "13582bcf2effc85b7bf3d3f5532e686bc1c9ce86bb009d10f0ec33cbe92299dd",
    },
    OnnxModelFile {
        remote_path: "special_tokens_map.json",
        local_name: "special_tokens_map.json",
        sha256: "5d5b662e421ea9fac075174bb0688ee0d9431699900b90662acd44b2a350503a",
    },
    OnnxModelFile {
        remote_path: "tokenizer_config.json",
        local_name: "tokenizer_config.json",
        sha256: "0b29c7bfc889e53b36d9dd3e686dd4300f6525110eaa98c76a5dafceb2029f53",
    },
];

const BALANCED_BGE_BASE_FILES: &[OnnxModelFile] = &[
    OnnxModelFile {
        remote_path: "onnx/model_int8.onnx",
        local_name: "model_int8.onnx",
        sha256: "b83dfe249580ff1c2d0dcebe61ee565b1f6dcd5c2469632773d4508b9efd0889",
    },
    OnnxModelFile {
        remote_path: "tokenizer.json",
        local_name: "tokenizer.json",
        sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
    },
    OnnxModelFile {
        remote_path: "config.json",
        local_name: "config.json",
        sha256: "d83c21fa7366994560727112ef0a31d8a2ec1c280c2a3e66326fdb877f64c91e",
    },
    OnnxModelFile {
        remote_path: "special_tokens_map.json",
        local_name: "special_tokens_map.json",
        sha256: "b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3",
    },
    OnnxModelFile {
        remote_path: "tokenizer_config.json",
        local_name: "tokenizer_config.json",
        sha256: "9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3",
    },
];

const MULTILINGUAL_ARCTIC_V2_FILES: &[OnnxModelFile] = &[
    OnnxModelFile {
        remote_path: "onnx/model_int8.onnx",
        local_name: "model_int8.onnx",
        sha256: "03d923bb1850ebdccb068e2f3abd8aa43fe81c50d07d037ef103fe3d0fb78e3b",
    },
    OnnxModelFile {
        remote_path: "tokenizer.json",
        local_name: "tokenizer.json",
        sha256: "f1cc44ad7faaeec47241864835473fd5403f2da94673f3f764a77ebcb0a803ec",
    },
    OnnxModelFile {
        remote_path: "config.json",
        local_name: "config.json",
        sha256: "2e0b386e7a826903b06c301f8d4dde2ac6279f7ccd3ea11f3911019a1ee0bc05",
    },
    OnnxModelFile {
        remote_path: "special_tokens_map.json",
        local_name: "special_tokens_map.json",
        sha256: "8c785abebea9ae3257b61681b4e6fd8365ceafde980c21970d001e834cf10835",
    },
    OnnxModelFile {
        remote_path: "tokenizer_config.json",
        local_name: "tokenizer_config.json",
        sha256: "6f00514620aff01ba8b7291b2394e98daca5be264cb743805232d9ae27494b2a",
    },
];

const HEAVY_BGE_M3_FILES: &[OnnxModelFile] = &[
    OnnxModelFile {
        remote_path: "onnx/model_int8.onnx",
        local_name: "model_int8.onnx",
        sha256: "a206e10e995aa2a833924bcd725ba5dd6c3425cd34bac3cf2b5677cd2a1c51d6",
    },
    OnnxModelFile {
        remote_path: "tokenizer.json",
        local_name: "tokenizer.json",
        sha256: "6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790",
    },
    OnnxModelFile {
        remote_path: "config.json",
        local_name: "config.json",
        sha256: "734a79bf12d388c1467a4e3ab625f45de7f6906cffcfb93a1eca1787504bed95",
    },
    OnnxModelFile {
        remote_path: "special_tokens_map.json",
        local_name: "special_tokens_map.json",
        sha256: "8c785abebea9ae3257b61681b4e6fd8365ceafde980c21970d001e834cf10835",
    },
    OnnxModelFile {
        remote_path: "tokenizer_config.json",
        local_name: "tokenizer_config.json",
        sha256: "7e4c1cc848840aeccdd763458c18dd525eb0f795c992e00ebe9c28554e7db2d4",
    },
];

/// Curated catalog of ungated, MIT/Apache-2.0 local ONNX embedding tiers.
pub const ONNX_CATALOG: &[OnnxModelSpec] = &[
    OnnxModelSpec {
        preset: "balanced",
        model_id: "BAAI/bge-base-en-v1.5",
        hf_repo: "Xenova/bge-base-en-v1.5",
        dir_slug: "bge-base-en-v1.5-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "MIT",
        native_dims: 768,
        default_dims: 768,
        supported_mrl_dims: &[768],
        pooling: PoolingMode::Cls,
        pad_id: 0,
        pad_token: "[PAD]",
        model_max_pos: 512,
        micro_batch_size: 4,
        min_similarity: 0.58,
        approx_disk_mb: 110,
        approx_daemon_rss_mb: 420,
        summary: "Default English tier: #1 EN/fuzzy recall, lower RAM & faster queries than bge-small",
        files: BALANCED_BGE_BASE_FILES,
    },
    OnnxModelSpec {
        preset: "fast",
        model_id: "BAAI/bge-small-en-v1.5",
        hf_repo: "Qdrant/bge-small-en-v1.5-onnx-Q",
        dir_slug: "bge-small-en-v1.5-onnx-Q",
        onnx_local_name: "model_optimized.onnx",
        license: "MIT",
        native_dims: 384,
        default_dims: 384,
        supported_mrl_dims: &[384],
        pooling: PoolingMode::Cls,
        pad_id: 0,
        pad_token: "[PAD]",
        model_max_pos: 512,
        micro_batch_size: 8,
        min_similarity: 0.62,
        approx_disk_mb: 67,
        approx_daemon_rss_mb: 450,
        summary: "Smallest disk download (67 MB, 384D) & legacy v1.3 fallback for constrained/headless machines",
        files: FAST_BGE_SMALL_FILES,
    },
    OnnxModelSpec {
        preset: "multilingual",
        model_id: "Snowflake/snowflake-arctic-embed-m-v2.0",
        hf_repo: "Snowflake/snowflake-arctic-embed-m-v2.0",
        dir_slug: "snowflake-arctic-embed-m-v2.0-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "Apache-2.0",
        native_dims: 768,
        default_dims: 256,
        supported_mrl_dims: &[256, 768],
        pooling: PoolingMode::Cls,
        pad_id: 1,
        pad_token: "<pad>",
        model_max_pos: 8192,
        micro_batch_size: 4,
        min_similarity: 0.32,
        approx_disk_mb: 328,
        approx_daemon_rss_mb: 1025,
        summary: "Multilingual/CJK tier: MRL 256D default (tiny 6.5 MB/25K int8 slab), strong EN+JA cross-lingual",
        files: MULTILINGUAL_ARCTIC_V2_FILES,
    },
    OnnxModelSpec {
        preset: "heavy",
        model_id: "BAAI/bge-m3",
        hf_repo: "Xenova/bge-m3",
        dir_slug: "bge-m3-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "MIT",
        native_dims: 1024,
        default_dims: 1024,
        supported_mrl_dims: &[1024],
        pooling: PoolingMode::Cls,
        pad_id: 1,
        pad_token: "<pad>",
        model_max_pos: 8192,
        micro_batch_size: 2,
        min_similarity: 0.30,
        approx_disk_mb: 586,
        approx_daemon_rss_mb: 2800,
        summary: "Heavyweight 100+ language 1024D tier for >=32 GB free-RAM workstations (prefer HTTP/GPU when available)",
        files: HEAVY_BGE_M3_FILES,
    },
];

/// Default ONNX catalog preset (`balanced` = `BAAI/bge-base-en-v1.5`).
pub fn default_onnx_spec() -> &'static OnnxModelSpec {
    &ONNX_CATALOG[0]
}

/// Legacy v1.3 ONNX catalog preset (`fast` = `BAAI/bge-small-en-v1.5`).
pub fn legacy_fast_onnx_spec() -> &'static OnnxModelSpec {
    &ONNX_CATALOG[1]
}

/// Look up a built-in ONNX model spec by preset alias, canonical model ID, HF repo, or dir slug.
pub fn lookup_onnx_model(name: &str) -> Option<&'static OnnxModelSpec> {
    let q = name.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    match q.as_str() {
        "balanced" | "base" | "bge-base" | "bge-base-en" | "bge-base-en-v1.5" => {
            return Some(&ONNX_CATALOG[0]);
        }
        "fast" | "light" | "small" | "bge-small" | "bge-small-en" | "bge-small-en-v1.5" => {
            return Some(&ONNX_CATALOG[1]);
        }
        "multilingual" | "multi" | "arctic" | "arctic-m-v2" | "snowflake-arctic-embed-m-v2.0" => {
            return Some(&ONNX_CATALOG[2]);
        }
        "heavy" | "m3" | "bge-m3" => {
            return Some(&ONNX_CATALOG[3]);
        }
        _ => {}
    }
    ONNX_CATALOG.iter().find(|s| {
        s.preset.eq_ignore_ascii_case(&q)
            || s.model_id.eq_ignore_ascii_case(&q)
            || s.hf_repo.eq_ignore_ascii_case(&q)
            || s.dir_slug.eq_ignore_ascii_case(&q)
    })
}

/// Resolve the active ONNX model spec for `config` (honoring legacy `bge-small-en-v1.5-onnx-Q`
/// fallback when `config.models_dir()` resolves to that legacy directory).
pub fn resolve_onnx_spec(config: &ChronicleConfig) -> &'static OnnxModelSpec {
    let mdir = config.models_dir();
    if let Some(dir_name) = mdir.file_name().and_then(|s| s.to_str())
        && let Some(by_dir) = ONNX_CATALOG
            .iter()
            .find(|s| s.dir_slug.eq_ignore_ascii_case(dir_name))
    {
        return by_dir;
    }
    lookup_onnx_model(&config.embedding_model).unwrap_or_else(default_onnx_spec)
}

/// Parse a Linux sysfs CPU list (e.g. `"0-3,8-11"` or `"0"`) into sorted unique CPU indices.
pub fn parse_cpulist(spec: &str) -> Vec<usize> {
    let mut cpus = Vec::new();
    for part in spec.trim().split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                if start <= end && end.saturating_sub(start) <= 4096 {
                    cpus.extend(start..=end);
                }
            }
        } else if let Ok(cpu) = p.parse::<usize>() {
            cpus.push(cpu);
        }
    }
    cpus.sort_unstable();
    cpus.dedup();
    cpus
}

/// Parse Linux cgroup v2 `cpu.max` (`"<quota_us> <period_us>"`, or `"max <period_us>"`) into an
/// integer core cap (minimum 1 when limited, `None` when unlimited).
pub fn parse_cgroup_cpu_quota_v2(raw: &str) -> Option<usize> {
    let mut parts = raw.split_whitespace();
    let quota_s = parts.next()?;
    let period_s = parts.next()?;
    if quota_s == "max" {
        return None;
    }
    let quota: u64 = quota_s.parse().ok()?;
    let period: u64 = period_s.parse().ok()?;
    if quota == 0 || period == 0 {
        return None;
    }
    Some(((quota / period) as usize).max(1))
}

/// Parse Linux cgroup v1 `cpu.cfs_quota_us` and `cpu.cfs_period_us` into an integer core cap.
pub fn parse_cgroup_cpu_quota_v1(quota_raw: &str, period_raw: &str) -> Option<usize> {
    let quota: i64 = quota_raw.trim().parse().ok()?;
    let period: i64 = period_raw.trim().parse().ok()?;
    if quota <= 0 || period <= 0 {
        return None;
    }
    Some(((quota / period) as usize).max(1))
}

/// Detect physical performance cores from a Linux `/sys` tree (testable on any host OS):
/// 1. Prefers hybrid P-core mask `<sys>/devices/cpu_core/cpus` (Intel 12th+ gen / Core Ultra).
/// 2. Else checks `<sys>/devices/system/cpu/cpu<N>/cpu_capacity` (ARM64 big.LITTLE / Asahi).
/// 3. Else checks `<sys>/devices/system/cpu/cpu<N>/cpufreq/cpuinfo_max_freq` (older hybrid kernels).
/// 4. Deduplicates SMT / Hyper-Threading siblings via `topology/core_id` + `physical_package_id`
///    (or `topology/thread_siblings_list`) so ORT never schedules onto E-cores or SMT siblings.
pub fn linux_perf_physical_cores_from_sysfs(sys_root: &Path) -> Option<usize> {
    let cpu_root = sys_root.join("devices").join("system").join("cpu");
    let mut online: Vec<usize> = std::fs::read_to_string(cpu_root.join("online"))
        .ok()
        .map(|s| parse_cpulist(&s))
        .unwrap_or_default();
    if online.is_empty() {
        if let Ok(entries) = std::fs::read_dir(&cpu_root) {
            for ent in entries.flatten() {
                let name = ent.file_name();
                let s = name.to_string_lossy();
                if let Some(rest) = s.strip_prefix("cpu")
                    && !rest.is_empty()
                    && rest.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(idx) = rest.parse::<usize>()
                {
                    online.push(idx);
                }
            }
        }
        online.sort_unstable();
        online.dedup();
    }
    if online.is_empty() {
        return None;
    }

    // Step 1: isolate hybrid performance-core logical CPUs when present.
    let hybrid_p_cpus =
        std::fs::read_to_string(sys_root.join("devices").join("cpu_core").join("cpus"))
            .ok()
            .map(|s| parse_cpulist(&s))
            .unwrap_or_default();

    let candidates: Vec<usize> = if !hybrid_p_cpus.is_empty() {
        let online_set: std::collections::HashSet<usize> = online.iter().copied().collect();
        let filtered: Vec<usize> = hybrid_p_cpus
            .into_iter()
            .filter(|c| online_set.contains(c))
            .collect();
        if filtered.is_empty() {
            online
        } else {
            filtered
        }
    } else {
        // ARM64 big.LITTLE / Apple Asahi `cpu_capacity`
        let caps: Vec<(usize, u64)> = online
            .iter()
            .filter_map(|&c| {
                let raw =
                    std::fs::read_to_string(cpu_root.join(format!("cpu{c}")).join("cpu_capacity"))
                        .ok()?;
                Some((c, raw.trim().parse::<u64>().ok()?))
            })
            .collect();
        if caps.len() == online.len() && !caps.is_empty() {
            let min_c = caps.iter().map(|&(_, v)| v).min().unwrap_or(0);
            let max_c = caps.iter().map(|&(_, v)| v).max().unwrap_or(0);
            if max_c > min_c {
                // Keep all performance/big cores within 75% of max capacity (e.g. 1+3+4 prime+big
                // SoCs keep all 4 big+prime cores while excluding little/E-cores at ~35-50%).
                caps.into_iter()
                    .filter(|&(_, v)| v.saturating_mul(100) >= max_c.saturating_mul(75))
                    .map(|(c, _)| c)
                    .collect()
            } else {
                online
            }
        } else {
            // Fallback for older hybrid kernels exposing heterogeneous `cpuinfo_max_freq`
            let freqs: Vec<(usize, u64)> = online
                .iter()
                .filter_map(|&c| {
                    let raw = std::fs::read_to_string(
                        cpu_root
                            .join(format!("cpu{c}"))
                            .join("cpufreq")
                            .join("cpuinfo_max_freq"),
                    )
                    .ok()?;
                    Some((c, raw.trim().parse::<u64>().ok()?))
                })
                .collect();
            if freqs.len() == online.len() && !freqs.is_empty() {
                let min_f = freqs.iter().map(|&(_, v)| v).min().unwrap_or(0);
                let max_f = freqs.iter().map(|&(_, v)| v).max().unwrap_or(0);
                if min_f > 0 && max_f.saturating_mul(100) >= min_f.saturating_mul(115) {
                    freqs
                        .into_iter()
                        .filter(|&(_, v)| v.saturating_mul(100) >= max_f.saturating_mul(95))
                        .map(|(c, _)| c)
                        .collect()
                } else {
                    online
                }
            } else {
                online
            }
        }
    };

    // Step 2: deduplicate SMT / Hyper-Threading siblings into physical cores.
    // Prefer `thread_siblings_list` first because ARM64 device-tree `core_id` restarts at 0 per
    // cluster (e.g. RK3588, Asahi M1 Max), whereas `thread_siblings_list` uses unique global CPU IDs.
    let mut physical_keys: std::collections::HashSet<(i64, i64)> = std::collections::HashSet::new();
    for &c in &candidates {
        let topo = cpu_root.join(format!("cpu{c}")).join("topology");
        if let Some(min_sib) = std::fs::read_to_string(topo.join("thread_siblings_list"))
            .ok()
            .and_then(|s| parse_cpulist(&s).into_iter().next())
        {
            physical_keys.insert((-1, min_sib as i64));
        } else if let Some(cid) = std::fs::read_to_string(topo.join("core_id"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
        {
            let pkg_id = std::fs::read_to_string(topo.join("physical_package_id"))
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(0);
            physical_keys.insert((pkg_id, cid));
        } else {
            physical_keys.insert((-2, c as i64));
        }
    }
    (!physical_keys.is_empty()).then_some(physical_keys.len())
}

/// Parse a raw `GetLogicalProcessorInformationEx(RelationProcessorCore, ...)` byte buffer into
/// the count of physical cores at the highest `EfficiencyClass` (P-cores on Intel hybrid / ARM64
/// big.LITTLE, or all physical cores excluding SMT on homogeneous AMD/Intel/Snapdragon CPUs).
pub fn parse_windows_processor_core_records(buf: &[u8]) -> Option<usize> {
    let mut offset = 0usize;
    let mut classes = Vec::new();
    while offset + 8 <= buf.len() {
        let relationship = u32::from_le_bytes(buf[offset..offset + 4].try_into().ok()?);
        let size = u32::from_le_bytes(buf[offset + 4..offset + 8].try_into().ok()?) as usize;
        if size < 8 || offset.saturating_add(size) > buf.len() {
            break;
        }
        // RelationProcessorCore == 0; PROCESSOR_RELATIONSHIP begins at offset + 8:
        // byte 0 = Flags, byte 1 = EfficiencyClass.
        if relationship == 0 && size >= 10 {
            classes.push(buf[offset + 9]);
        }
        offset += size;
    }
    let max_eff = *classes.iter().max()?;
    let count = classes.iter().filter(|&&c| c == max_eff).count();
    (count > 0).then_some(count)
}

#[cfg(windows)]
fn windows_perf_physical_cores() -> Option<usize> {
    const RELATION_PROCESSOR_CORE: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalProcessorInformationEx(
            relationship_type: u32,
            buffer: *mut u8,
            returned_length: *mut u32,
        ) -> i32;
        fn GetLastError() -> u32;
    }
    let mut len: u32 = 0;
    let ok = unsafe {
        GetLogicalProcessorInformationEx(RELATION_PROCESSOR_CORE, std::ptr::null_mut(), &mut len)
    };
    if ok != 0 || len == 0 {
        return None;
    }
    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let cap = (len as usize).min(1024 * 1024);
    let mut buf = vec![0u8; cap];
    let mut out_len = cap as u32;
    let ok2 = unsafe {
        GetLogicalProcessorInformationEx(RELATION_PROCESSOR_CORE, buf.as_mut_ptr(), &mut out_len)
    };
    if ok2 == 0 {
        return None;
    }
    buf.truncate((out_len as usize).min(buf.len()));
    parse_windows_processor_core_records(&buf)
}

/// Parse `/proc/self/cgroup` and walk from the process's actual cgroup directory up to
/// `cgroup_root` to find the tightest cgroup v2 (`cpu.max`) or v1 (`cpu.cfs_quota_us`) CPU cap.
/// Works identically for root cgroups, `--cgroupns=host` containers, and nested systemd slices.
pub fn linux_cgroup_cpu_cap_from(proc_self_cgroup: &str, cgroup_root: &Path) -> Option<usize> {
    let mut tightest: Option<usize> = None;
    let mut rel_v2: Option<&str> = None;
    let mut rel_v1_cpu: Option<&str> = None;
    for line in proc_self_cgroup.lines() {
        let mut parts = line.splitn(3, ':');
        let hierarchy = parts.next().unwrap_or("");
        let controllers = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("").trim();
        if hierarchy == "0" && controllers.is_empty() {
            rel_v2 = Some(path);
        } else if controllers
            .split(',')
            .any(|c| c == "cpu" || c == "cpu,cpuacct")
        {
            rel_v1_cpu = Some(path);
        }
    }

    // Walk cgroup v2 path from leaf up to cgroup_root so parent slice caps are also honored.
    let v2_rel = rel_v2.unwrap_or("/").trim_start_matches('/');
    let mut cur = if v2_rel.is_empty() {
        cgroup_root.to_path_buf()
    } else {
        cgroup_root.join(v2_rel)
    };
    loop {
        if let Ok(raw) = std::fs::read_to_string(cur.join("cpu.max"))
            && let Some(cap) = parse_cgroup_cpu_quota_v2(&raw)
        {
            tightest = Some(tightest.map_or(cap, |t| t.min(cap)));
        }
        if cur == cgroup_root {
            break;
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if !parent.starts_with(cgroup_root) {
            break;
        }
        cur = parent.to_path_buf();
    }

    // Also check cgroup v1 `cpu` (or `cpu,cpuacct`) controller path when present.
    let v1_rel = rel_v1_cpu.unwrap_or("/").trim_start_matches('/');
    for sub in ["cpu", "cpu,cpuacct"] {
        let base = cgroup_root.join(sub);
        if !base.is_dir() {
            continue;
        }
        let mut c1 = if v1_rel.is_empty() {
            base.clone()
        } else {
            base.join(v1_rel)
        };
        loop {
            if let (Ok(q), Ok(p)) = (
                std::fs::read_to_string(c1.join("cpu.cfs_quota_us")),
                std::fs::read_to_string(c1.join("cpu.cfs_period_us")),
            ) && let Some(cap) = parse_cgroup_cpu_quota_v1(&q, &p)
            {
                tightest = Some(tightest.map_or(cap, |t| t.min(cap)));
            }
            if c1 == base {
                break;
            }
            let Some(parent) = c1.parent() else {
                break;
            };
            if !parent.starts_with(&base) {
                break;
            }
            c1 = parent.to_path_buf();
        }
    }
    tightest
}

#[cfg(target_os = "linux")]
fn linux_cgroup_cpu_cap() -> Option<usize> {
    let proc_cg = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    linux_cgroup_cpu_cap_from(&proc_cg, Path::new("/sys/fs/cgroup"))
}

/// Detect physical performance CPU core count across macOS, Linux, and Windows:
/// - **macOS:** `sysctl hw.perflevel0.logicalcpu` (Apple Silicon P-cores) or `hw.physicalcpu` (Intel).
/// - **Linux:** sysfs hybrid `cpu_core/cpus` / `cpu_capacity` / `cpuinfo_max_freq` + SMT dedup,
///   clamped by process affinity (`available_parallelism`) and cgroup v2/v1 CPU quota.
/// - **Windows:** Win32 `GetLogicalProcessorInformationEx(RelationProcessorCore)` highest
///   `EfficiencyClass` (P-cores on hybrid Intel/ARM64, physical cores excluding SMT on AMD/Xeon),
///   clamped by process affinity (`available_parallelism`).
pub fn perf_core_count() -> usize {
    let avail = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1);

    #[cfg(target_os = "macos")]
    {
        for key in ["hw.perflevel0.logicalcpu", "hw.physicalcpu"] {
            if let Ok(out) = std::process::Command::new("sysctl")
                .args(["-n", key])
                .output()
                && out.status.success()
                && let Ok(n) = String::from_utf8_lossy(&out.stdout).trim().parse::<usize>()
                && n > 0
            {
                return n.min(avail).clamp(1, 32);
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut cap = avail;
        if let Some(cg) = linux_cgroup_cpu_cap() {
            cap = cap.min(cg);
        }
        if let Some(phys_p) = linux_perf_physical_cores_from_sysfs(Path::new("/sys")) {
            return phys_p.min(cap).clamp(1, 32);
        }
        (cap / 2).clamp(1, 16).min(cap)
    }

    #[cfg(windows)]
    {
        if let Some(phys_p) = windows_perf_physical_cores() {
            return phys_p.min(avail).clamp(1, 32);
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        if avail <= 2 {
            avail
        } else {
            (avail / 2).clamp(2, 16)
        }
    }
}

/// Recommended intra-op thread count for explicit bulk CLI backfill (`embed-missing`, `backfill-prepare`).
pub fn bulk_embed_threads() -> usize {
    perf_core_count().clamp(1, 8)
}

/// Deterministic, RAM- and P-core-aware `(sessions, intra_threads_per_session)` layout for bulk CLI
/// backfill (cross-platform: macOS Apple Silicon, Linux x86_64/ARM64/Docker, Windows hybrid/SMT).
///
/// Key invariants (empirically verified on hybrid silicon):
/// - `sessions * threads_per_session <= p_cores` so ORT never spills onto slow E-cores or SMT siblings.
/// - Single-session ORT caps at `4` threads (beyond 4 threads on 1 session hits GEMM barrier Amdahl wall).
/// - Low-RAM hosts/containers (`< 1.5 GB` available) stay single-session to avoid OOM.
pub fn bulk_embed_worker_layout_for(
    spec: &OnnxModelSpec,
    p_cores: usize,
    avail_ram_mb: Option<u64>,
) -> (usize, usize) {
    let p_cores = p_cores.max(1);
    let tight_ram = avail_ram_mb.is_some_and(|a| a < 1536);
    if tight_ram || p_cores < 4 {
        return (1, p_cores.clamp(1, 4));
    }

    if spec.approx_daemon_rss_mb <= 500 {
        let can_2 = avail_ram_mb.is_none_or(|a| a >= 2048);
        let can_3 = avail_ram_mb.is_none_or(|a| a >= 4096);
        let can_4 = avail_ram_mb.is_none_or(|a| a >= 6144);
        if p_cores >= 16 && can_4 {
            (4, 4)
        } else if p_cores >= 12 && can_3 {
            (3, 4)
        } else if p_cores >= 8 && can_2 {
            (2, 4)
        } else if p_cores >= 6 && can_2 {
            (2, 3)
        } else if can_2 {
            (2, 2)
        } else {
            (1, p_cores.clamp(1, 4))
        }
    } else if spec.approx_daemon_rss_mb <= 1200
        && p_cores >= 8
        && avail_ram_mb.is_some_and(|a| a >= 12288)
    {
        // High-RAM workstations (e.g. >= 12 GB free, >= 8 P-cores) can safely run 2 Arctic sessions.
        (2, 4)
    } else {
        (1, p_cores.clamp(2, 4))
    }
}

/// Recommended `(sessions, intra_threads_per_session)` layout for this machine's live P-cores & RAM.
pub fn bulk_embed_worker_layout(spec: &OnnxModelSpec) -> (usize, usize) {
    bulk_embed_worker_layout_for(
        spec,
        perf_core_count(),
        crate::setup::probe_available_ram_mb(),
    )
}

/// Populate bulk CLI ONNX worker settings on `config` unless overridden by `KIROKU_EMBED_SESSIONS` / `KIROKU_EMBED_THREADS`.
/// Reading `KIROKU_EMBED_SESSIONS` here (rather than globally in `from_env`) guarantees the
/// long-lived daemon/MCP server always stays single-session, and setting only `KIROKU_EMBED_THREADS`
/// stays single-session instead of multiplying threads across multiple sessions.
pub fn apply_bulk_embed_tuning(config: &mut ChronicleConfig) {
    let spec = resolve_onnx_spec(config);
    let (default_sessions, default_threads) = bulk_embed_worker_layout(spec);
    if config.embedding_sessions.is_none()
        && let Ok(raw) = std::env::var("KIROKU_EMBED_SESSIONS")
        && let Ok(n) = raw.trim().parse::<usize>()
        && n > 0
    {
        config.embedding_sessions = Some(n.clamp(1, 4));
    }
    if config.embedding_sessions.is_none() {
        // If user explicitly pinned KIROKU_EMBED_THREADS without KIROKU_EMBED_SESSIONS,
        // keep 1 session so `KIROKU_EMBED_THREADS=8` means 8 threads total, not 2x8=16.
        config.embedding_sessions = Some(if config.embedding_intra_threads.is_some() {
            1
        } else {
            default_sessions
        });
    } else if let Some(s) = config.embedding_sessions {
        config.embedding_sessions = Some(s.clamp(1, 4));
    }
    if config.embedding_intra_threads.is_none() {
        let s = config.embedding_sessions.unwrap_or(1).clamp(1, 4);
        let threads = if s == default_sessions {
            default_threads
        } else {
            (perf_core_count() / s).clamp(1, 4)
        };
        config.embedding_intra_threads = Some(threads);
    }
}

/// Built-in pinned SHA-256 digests for legacy `Qdrant/bge-small-en-v1.5-onnx-Q` model files
/// and official Microsoft ONNX Runtime `v1.20.1` archives & shared libraries.
pub const DEFAULT_BGE_MODEL_SHA256: &str =
    "51f1bd0addd6e859e42c2c8021a5e5461385bb676a649f4b269aa445449f2431";

pub fn default_bge_file_sha256(filename: &str) -> Option<&'static str> {
    legacy_fast_onnx_spec().file_sha256(filename)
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

/// Locate the ONNX model file inside `model_dir` for the active spec (falling back across
/// known filenames `model_int8.onnx` / `model_optimized.onnx` / `model.onnx` for custom installs).
pub fn resolve_onnx_model_path(model_dir: &Path, spec: Option<&OnnxModelSpec>) -> PathBuf {
    if let Some(s) = spec {
        let p = model_dir.join(s.onnx_local_name);
        if p.is_file() {
            return p;
        }
    }
    for cand in ["model_int8.onnx", "model_optimized.onnx", "model.onnx"] {
        let p = model_dir.join(cand);
        if p.is_file() {
            return p;
        }
    }
    // Only scan for arbitrary `*.onnx` filenames in custom (non-catalog) BYO model folders;
    // stock catalog presets must match their expected pinned filename so an unrelated `.onnx`
    // dropped into a stock directory can never silently substitute the graph.
    if spec.is_none()
        && let Ok(entries) = std::fs::read_dir(model_dir)
    {
        let mut onnx_files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("onnx"))
            })
            .collect();
        onnx_files.sort();
        if let Some(first) = onnx_files.into_iter().next() {
            return first;
        }
    }
    model_dir.join(spec.map_or("model_int8.onnx", |s| s.onnx_local_name))
}

/// Discover custom (non-stock) BYO ONNX model folders installed under `<data_dir>/models/<slug>/`
/// containing both `tokenizer.json` and at least one `*.onnx` file (Issue #34).
pub fn discover_custom_onnx_models(data_dir: &Path) -> Vec<Value> {
    let models_root = data_dir.join("models");
    let Ok(entries) = fs::read_dir(&models_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let Some(slug) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if ONNX_CATALOG
            .iter()
            .any(|s| s.dir_slug.eq_ignore_ascii_case(slug))
        {
            continue;
        }
        if !dir.join("tokenizer.json").is_file() {
            continue;
        }
        let onnx_path = resolve_onnx_model_path(&dir, None);
        if !onnx_path.is_file() {
            continue;
        }
        let size_bytes = fs::metadata(&onnx_path).map(|m| m.len()).unwrap_or(0);
        out.push(json!({
            "slug": slug,
            "path": dir.to_string_lossy(),
            "onnx_file": onnx_path.file_name().and_then(|s| s.to_str()).unwrap_or("model.onnx"),
            "size_bytes": size_bytes,
        }));
    }
    out
}

/// Verify pinned checksums of the ONNX model, tokenizer, and ONNX Runtime library before `dlopen`/load.
/// Enforces explicit `[embedder] model_sha256` / `ort_sha256` when configured; otherwise enforces
/// Kiroku's built-in SHA-256 pins for any catalog ONNX preset (`balanced`, `fast`, `multilingual`,
/// `heavy`) and ORT `v1.20.1` library unless `KIROKU_ALLOW_UNVERIFIED_ONNX=1` is set.
pub fn verify_onnx_checksums(config: &ChronicleConfig) -> Result<()> {
    let model_dir = config.models_dir();
    let matched_spec = model_dir
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|n| {
            ONNX_CATALOG
                .iter()
                .find(|s| s.dir_slug.eq_ignore_ascii_case(n))
        })
        .or_else(|| lookup_onnx_model(&config.embedding_model));

    let explicit_model_pin = config
        .embedding_model_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let default_model_pin = if !config.allow_unverified_onnx {
        matched_spec.map(|s| s.onnx_sha256())
    } else {
        None
    };
    let default_tokenizer_pin = if !config.allow_unverified_onnx && explicit_model_pin.is_none() {
        matched_spec.map(|s| s.tokenizer_sha256())
    } else {
        None
    };
    let default_ort_pin = if !config.allow_unverified_onnx {
        current_platform_ort_slug().and_then(default_ort_lib_sha256)
    } else {
        None
    };

    let env_ort_sha256 = std::env::var("KIROKU_ORT_SHA256")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let explicit_ort_pin: Option<&str> = config
        .ort_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(env_ort_sha256.as_deref());

    let custom_ort_dylib = std::env::var("ORT_DYLIB_PATH")
        .ok()
        .is_some_and(|s| !s.trim().is_empty());
    let norm_ep = normalize_execution_provider(&config.embedding_execution_provider);
    let is_hw_ep = matches!(
        norm_ep.as_str(),
        "directml"
            | "directml-npu"
            | "cuda"
            | "openvino"
            | "coreml"
            | "coreml-gpu"
            | "coreml-ane"
            | "tensorrt"
            | "rocm"
            | "migraphx"
            | "qnn"
            | "webgpu"
            | "onednn"
            | "acl"
            | "xnnpack"
            | "auto"
    );

    // When a user explicitly sets ORT_DYLIB_PATH for a hardware EP (`directml`, `cuda`, `openvino`,
    // `coreml`, etc.) and supplies `[embedder] ort_sha256` or `KIROKU_ORT_SHA256`, always honor
    // that user pin instead of rejecting against the CPU-only `default_ort_lib_sha256`. If no pin
    // is supplied yet and `allow_unverified_onnx` is false, fail closed with an actionable pin hint.
    if custom_ort_dylib && is_hw_ep && explicit_ort_pin.is_none() && !config.allow_unverified_onnx {
        let dylib_path = config.ort_dylib_path();
        let actual = sha256_file(&dylib_path)?;
        return Err(anyhow!(
            "[embedder] custom hardware EP (`{norm_ep}`) ORT_DYLIB_PATH {} requires an explicit SHA-256 pin (cannot verify against CPU-only default_ort_lib_sha256): set [embedder] ort_sha256 = \"{actual}\" or KIROKU_ORT_SHA256={actual} (or KIROKU_ALLOW_UNVERIFIED_ONNX=1)",
            dylib_path.display()
        ));
    }

    let model_expected = explicit_model_pin.or(default_model_pin);
    let ort_expected = explicit_ort_pin.or(default_ort_pin);

    let model_path = resolve_onnx_model_path(&model_dir, matched_spec);
    let checks = [
        ("model_sha256", model_expected, model_path),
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
    /// Actual runtime execution provider active for this embedder (e.g. `"cpu"`, `"coreml"`,
    /// `"cuda"`, or `"cpu (fallback from cuda)"`). Returns `None` for non-ONNX backends.
    fn active_execution_provider(&self) -> Option<String> {
        None
    }
    /// Release cached inference sessions (e.g. ONNX Runtime) if unused for at least `idle_for`.
    /// Returns `true` if a live session was unloaded. Non-ONNX backends are a no-op.
    fn unload_if_idle(&self, _idle_for: Duration) -> bool {
        false
    }
    /// Whether an in-memory inference session is currently loaded (diagnostics/telemetry).
    fn is_session_loaded(&self) -> bool {
        false
    }
}

/// Hint the platform C allocator to return freed heap pages (e.g., after dropping an ONNX
/// Runtime session or trimming SQLite caches) back to the OS kernel immediately (Issue #47).
pub fn release_os_heap_pages() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(
                zone: *mut libc::c_void,
                goal: libc::size_t,
            ) -> libc::size_t;
        }
        unsafe {
            let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: libc::size_t) -> libc::c_int;
        }
        unsafe {
            let _ = malloc_trim(0);
        }
    }
}

/// On-disk binary format for a vector BLOB stored in SQLite `embeddings.vector` (Issue #35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorStorageFormat {
    /// Legacy/lossless little-endian `f32` (`dims * 4` bytes, no header).
    F32,
    /// Compact IEEE-754 `f16` (`"KH"` magic + `dims * 2` bytes; `2.0×` smaller, 10/10 recall).
    F16,
    /// Compact symmetric per-vector `i8` (`"K8"` magic + `f32` scale + `dims` bytes; `3.97×` smaller).
    Int8,
}

impl VectorStorageFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F16 => "f16",
            Self::Int8 => "i8",
        }
    }
}

/// Minimum vector dimension for compact tagged on-disk formats (`f16` / `i8`). Below 8 dims
/// (only synthetic toy tests), `encode_vector_with_format` falls back to plain `f32` so the
/// byte lengths `dims + 6 < dims * 2 + 2 < dims * 4` are strictly disjoint and unambiguous.
const COMPACT_VECTOR_MIN_DIMS: usize = 8;
const MAGIC_F16: [u8; 2] = *b"KH";
const MAGIC_I8: [u8; 2] = *b"K8";

/// Resolve the target on-disk vector format for a given `[embedder] storage_quant` mode and scope.
pub fn resolve_storage_vector_format(storage_quant: &str, scope: &str) -> VectorStorageFormat {
    match crate::config::normalize_storage_quant(storage_quant).as_str() {
        "f32" => VectorStorageFormat::F32,
        "f16" => VectorStorageFormat::F16,
        "i8" => VectorStorageFormat::Int8,
        // "auto": raw_index -> i8 (3.97x smaller, 94.7% of all vectors);
        // episodes/chapters/facts -> f16 (2x smaller, 10/10 top-10 recall).
        _ => {
            if scope == "raw_index" {
                VectorStorageFormat::Int8
            } else {
                VectorStorageFormat::F16
            }
        }
    }
}

/// Detect the on-disk format of a stored `embeddings.vector` BLOB.
pub fn detect_vector_format(blob: &[u8], dims: usize) -> Option<VectorStorageFormat> {
    if dims == 0 {
        return None;
    }
    if blob.len() == dims * 4 {
        Some(VectorStorageFormat::F32)
    } else if dims >= COMPACT_VECTOR_MIN_DIMS
        && blob.len() == dims * 2 + 2
        && blob[0..2] == MAGIC_F16
    {
        Some(VectorStorageFormat::F16)
    } else if dims >= COMPACT_VECTOR_MIN_DIMS && blob.len() == dims + 6 && blob[0..2] == MAGIC_I8 {
        let scale = f32::from_le_bytes([blob[2], blob[3], blob[4], blob[5]]);
        if scale.is_finite() && scale >= 0.0 {
            Some(VectorStorageFormat::Int8)
        } else {
            None
        }
    } else {
        None
    }
}

#[inline]
fn f32_to_f16(v: f32) -> u16 {
    if !v.is_finite() {
        return 0;
    }
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x007f_ffff;
    if exp == 0 {
        return sign;
    }
    let unb = exp - 127;
    if unb > 15 {
        return sign | 0x7bff;
    }
    if unb < -25 {
        return sign;
    }
    if unb < -14 {
        let mant = 0x0080_0000 | frac;
        let shift = (-14 - unb) as u32 + 13;
        let half_lsb = 1u32 << (shift - 1);
        let rounded = mant + half_lsb + ((mant >> shift) & 1) - 1;
        return sign | ((rounded >> shift) as u16);
    }
    let f16_exp = (unb + 15) as u32;
    let round_bit = 0x0000_1000u32;
    let rounded = frac + round_bit - 1 + ((frac >> 13) & 1);
    if rounded >= 0x0080_0000 {
        let next_exp = f16_exp + 1;
        if next_exp >= 31 {
            return sign | 0x7bff;
        }
        return sign | ((next_exp as u16) << 10);
    }
    sign | ((f16_exp as u16) << 10) | ((rounded >> 13) as u16)
}

#[inline]
fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x03ff) as u32;
    let bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let mut m = frac;
            let mut e: i32 = -14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03ff;
            sign | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        0
    } else {
        sign | ((exp + 112) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

pub fn encode_vector(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &f in vec {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

/// Encode `vec` into the requested on-disk binary format (`f32`, `f16`, or `i8`).
pub fn encode_vector_with_format(vec: &[f32], fmt: VectorStorageFormat) -> Vec<u8> {
    // Preserve exact IEEE-754 bits for tiny synthetic dims OR non-finite elements (never silently
    // launder NaN/Inf into 0.0 inside compact f16/i8 encodings).
    if vec.len() < COMPACT_VECTOR_MIN_DIMS || vec.iter().any(|v| !v.is_finite()) {
        return encode_vector(vec);
    }
    match fmt {
        VectorStorageFormat::F32 => encode_vector(vec),
        VectorStorageFormat::F16 => {
            let mut out = Vec::with_capacity(2 + vec.len() * 2);
            out.extend_from_slice(&MAGIC_F16);
            for &f in vec {
                out.extend_from_slice(&f32_to_f16(f).to_le_bytes());
            }
            out
        }
        VectorStorageFormat::Int8 => {
            let (q, scale) = quantize_f32_to_i8(vec);
            let mut out = Vec::with_capacity(6 + q.len());
            out.extend_from_slice(&MAGIC_I8);
            out.extend_from_slice(&scale.to_le_bytes());
            for b in q {
                out.push(b as u8);
            }
            out
        }
    }
}

/// Decode any supported on-disk vector BLOB (`f32`, `f16`, or `i8`) into `dst` as `f32`.
pub fn decode_vector_into(blob: &[u8], dims: usize, dst: &mut Vec<f32>) -> bool {
    match detect_vector_format(blob, dims) {
        Some(VectorStorageFormat::F32) => {
            dst.reserve(dims);
            for chunk in blob.chunks_exact(4) {
                dst.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
            true
        }
        Some(VectorStorageFormat::F16) => {
            dst.reserve(dims);
            for chunk in blob[2..].chunks_exact(2) {
                let h = u16::from_le_bytes([chunk[0], chunk[1]]);
                dst.push(f16_to_f32(h));
            }
            true
        }
        Some(VectorStorageFormat::Int8) => {
            let scale = f32::from_le_bytes([blob[2], blob[3], blob[4], blob[5]]);
            if !scale.is_finite() {
                return false;
            }
            dst.reserve(dims);
            for &b in &blob[6..] {
                dst.push((b as i8) as f32 * scale);
            }
            true
        }
        None => false,
    }
}

/// Decode any supported on-disk vector BLOB (`i8`, `f16`, or `f32`) directly into a contiguous
/// `i8` slab + per-row `f32` dequant scale. On-disk `i8` (`"K8"`) takes a pure zero-math memcpy
/// fast path with zero quantization CPU overhead.
pub fn decode_vector_into_i8(
    blob: &[u8],
    dims: usize,
    dst: &mut Vec<i8>,
    scales: &mut Vec<f32>,
) -> bool {
    match detect_vector_format(blob, dims) {
        Some(VectorStorageFormat::Int8) => {
            let scale = f32::from_le_bytes([blob[2], blob[3], blob[4], blob[5]]);
            if !scale.is_finite() {
                return false;
            }
            dst.reserve(dims);
            dst.extend(blob[6..].iter().map(|&b| b as i8));
            scales.push(scale);
            true
        }
        Some(VectorStorageFormat::F16) => {
            let mut max_abs = 0.0f32;
            for chunk in blob[2..].chunks_exact(2) {
                let v = f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]]));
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
            for chunk in blob[2..].chunks_exact(2) {
                let v = f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]]));
                dst.push((v * inv).round().clamp(-127.0, 127.0) as i8);
            }
            scales.push(scale);
            true
        }
        Some(VectorStorageFormat::F32) => {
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
        None => false,
    }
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
                .redirects(0)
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
        // Bound tokenization + encoding memory on huge multi-chunk calls (e.g. 128 x 90 KB docs)
        // by processing at most 128 chunks per window while preserving full token-sort efficiency.
        const MAX_EMBED_WINDOW: usize = 128;
        if texts.len() > MAX_EMBED_WINDOW {
            let mut out = Vec::with_capacity(texts.len());
            for win in texts.chunks(MAX_EMBED_WINDOW) {
                out.extend(self.embed_raw_window(win)?);
            }
            return Ok(out);
        }
        self.embed_raw_window(texts)
    }

    fn embed_raw_window(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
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

/// Native ONNX embedder supporting Kiroku's curated model catalog (`fast`, `balanced`,
/// `multilingual`, `heavy`) with lazy session load, dynamic input binding (`token_type_ids`
/// omitted for XLM-R/Arctic), pooling + MRL truncation, length-sorted micro-batching, and
/// RAM-guarded sequence truncation.
pub struct OnnxEmbedder {
    model_name: String,
    model_dir: PathBuf,
    onnx_filename: String,
    dylib_path: PathBuf,
    dims: usize,
    pooling: PoolingMode,
    pad_id: u32,
    max_length: usize,
    micro_batch_size: usize,
    intra_threads: usize,
    num_sessions: usize,
    execution_provider: String,
    device_id: i32,
    prefixes: EmbedPrefixes,
    created_at: Instant,
    last_used_ms: AtomicU64,
    last_active_ep: Mutex<Option<String>>,
    init_lock: Mutex<()>,
    inner: RwLock<Option<Arc<OnnxRuntimePool>>>,
}

/// Backwards-compatible alias for [`OnnxEmbedder`].
pub type OnnxBgeEmbedder = OnnxEmbedder;

struct OnnxSessionSlot {
    session: Session,
}

struct OnnxRuntimePool {
    tokenizer: Tokenizer,
    sessions: Vec<Mutex<OnnxSessionSlot>>,
    has_token_type_ids: bool,
    active_ep: String,
}

impl OnnxEmbedder {
    pub fn new(model_name: String, model_dir: PathBuf, dylib_path: PathBuf) -> Self {
        let spec = lookup_onnx_model(&model_name).unwrap_or_else(legacy_fast_onnx_spec);
        Self::from_spec(
            model_name,
            model_dir,
            dylib_path,
            spec,
            None,
            DEFAULT_CHUNK_CHARS,
            2,
        )
    }

    pub fn from_spec(
        model_name: String,
        model_dir: PathBuf,
        dylib_path: PathBuf,
        spec: &'static OnnxModelSpec,
        configured_dims: Option<usize>,
        chunk_chars: usize,
        intra_threads: usize,
    ) -> Self {
        let prefixes = EmbedPrefixes::resolve(&model_name, None, None);
        let dims = spec.resolve_dims(configured_dims);
        let max_length = spec.effective_max_length(chunk_chars);
        Self {
            model_name,
            model_dir,
            onnx_filename: spec.onnx_local_name.to_string(),
            dylib_path,
            dims,
            pooling: spec.pooling,
            pad_id: spec.pad_id,
            max_length,
            micro_batch_size: spec.micro_batch_size.max(1),
            intra_threads: intra_threads.clamp(1, 16),
            num_sessions: 1,
            execution_provider: "cpu".to_string(),
            device_id: 0,
            prefixes,
            created_at: Instant::now(),
            last_used_ms: AtomicU64::new(0),
            last_active_ep: Mutex::new(None),
            init_lock: Mutex::new(()),
            inner: RwLock::new(None),
        }
    }

    pub fn with_num_sessions(mut self, num_sessions: usize) -> Self {
        self.num_sessions = num_sessions.clamp(1, 4);
        self
    }

    pub fn with_execution_provider(mut self, execution_provider: &str, device_id: i32) -> Self {
        self.execution_provider = normalize_execution_provider(execution_provider);
        self.device_id = device_id.max(0);
        self
    }

    pub fn with_prefixes(mut self, prefixes: EmbedPrefixes) -> Self {
        self.prefixes = prefixes;
        self
    }

    pub fn assets_present_for_spec(
        model_dir: &Path,
        dylib_path: &Path,
        spec: Option<&OnnxModelSpec>,
    ) -> bool {
        let onnx_path = resolve_onnx_model_path(model_dir, spec);
        onnx_path.is_file() && model_dir.join("tokenizer.json").is_file() && dylib_path.is_file()
    }

    pub fn assets_present(model_dir: &Path, dylib_path: &Path) -> bool {
        Self::assets_present_for_spec(model_dir, dylib_path, None)
    }

    fn now_ms(&self) -> u64 {
        (self.created_at.elapsed().as_millis() as u64).max(1)
    }

    fn touch_used(&self) {
        self.last_used_ms.store(self.now_ms(), Ordering::Release);
    }

    fn get_or_init(&self) -> Result<Arc<OnnxRuntimePool>> {
        if let Ok(guard) = self.inner.read()
            && let Some(pool) = guard.as_ref()
        {
            self.touch_used();
            return Ok(Arc::clone(pool));
        }

        let _init_guard = self
            .init_lock
            .lock()
            .map_err(|_| anyhow!("ONNX embedder init lock poisoned"))?;
        if let Ok(guard) = self.inner.read()
            && let Some(pool) = guard.as_ref()
        {
            self.touch_used();
            return Ok(Arc::clone(pool));
        }

        let pool = Arc::new(Self::init_pool(
            &self.model_dir,
            &self.onnx_filename,
            &self.dylib_path,
            self.max_length,
            self.intra_threads,
            self.num_sessions,
            &self.execution_provider,
            self.device_id,
        )?);
        if let Ok(mut ep_guard) = self.last_active_ep.lock() {
            *ep_guard = Some(pool.active_ep.clone());
        }
        let mut wguard = self
            .inner
            .write()
            .map_err(|_| anyhow!("ONNX embedder state lock poisoned"))?;
        *wguard = Some(Arc::clone(&pool));
        self.touch_used();
        Ok(pool)
    }

    fn build_cpu_session(
        env: &Environment,
        onnx_path: &Path,
        intra_threads: usize,
    ) -> Result<Session> {
        Session::builder(env)
            .map_err(|e| anyhow!("Session::builder: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::All)
            .map_err(|e| anyhow!("with_optimization_level: {e}"))?
            .with_intra_threads(intra_threads)
            .map_err(|e| anyhow!("with_intra_threads: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow!("with_inter_threads: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("with_memory_pattern: {e}"))?
            // Disable ORT's persistent CPU BFC memory arena so intermediate tensor buffers return
            // to the system allocator immediately instead of pinning peak RAM forever (Issue #47).
            .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])
            .map_err(|e| anyhow!("register CPU execution provider: {e}"))?
            .commit_from_file(onnx_path)
            .map_err(|e| anyhow!("load ONNX model {}: {e}", onnx_path.display()))
    }

    fn build_session_with_ep(
        env: &Environment,
        dylib_path: &Path,
        onnx_path: &Path,
        intra_threads: usize,
        target_ep: &str,
        device_id: i32,
    ) -> Result<(Session, String)> {
        let _ = dylib_path;
        if target_ep == "cpu" {
            let sess = Self::build_cpu_session(env, onnx_path, intra_threads)?;
            return Ok((sess, "cpu".to_string()));
        }
        if let Some(hw_ep) = build_ep_dispatch(target_ep, device_id) {
            let try_hw = Session::builder(env)
                .map_err(|e| anyhow!("Session::builder: {e}"))
                .and_then(|b| {
                    b.with_optimization_level(GraphOptimizationLevel::All)
                        .map_err(|e| anyhow!("with_optimization_level: {e}"))
                })
                .and_then(|b| {
                    b.with_intra_threads(intra_threads)
                        .map_err(|e| anyhow!("with_intra_threads: {e}"))
                })
                .and_then(|b| {
                    b.with_inter_threads(1)
                        .map_err(|e| anyhow!("with_inter_threads: {e}"))
                })
                .and_then(|b| {
                    b.with_memory_pattern(false)
                        .map_err(|e| anyhow!("with_memory_pattern: {e}"))
                })
                .and_then(|b| {
                    b.with_execution_providers([
                        hw_ep.error_on_failure(),
                        ep::CPU::default().with_arena_allocator(false).build(),
                    ])
                    .map_err(|e| anyhow!("register execution provider '{target_ep}': {e}"))
                })
                .and_then(|mut b| {
                    b.commit_from_file(onnx_path)
                        .map_err(|e| anyhow!("commit ONNX session with '{target_ep}': {e}"))
                });
            match try_hw {
                Ok(sess) => return Ok((sess, target_ep.to_string())),
                Err(v2_err) => {
                    // ORT 1.16–1.20.x (including Kiroku's bundled ORT 1.20.1) does not accept
                    // "CoreML" in generic SessionOptionsAppendExecutionProvider; fall back to
                    // the exported V1 C symbol OrtSessionOptionsAppendExecutionProvider_CoreML.
                    #[cfg(target_os = "macos")]
                    if matches!(target_ep, "coreml" | "coreml-gpu" | "coreml-ane")
                        && v2_err.to_string().contains("Unknown provider name")
                    {
                        let try_v1 = Session::builder(env)
                            .map_err(|e| anyhow!("Session::builder: {e}"))
                            .and_then(|b| {
                                b.with_optimization_level(GraphOptimizationLevel::All)
                                    .map_err(|e| anyhow!("with_optimization_level: {e}"))
                            })
                            .and_then(|b| {
                                b.with_intra_threads(intra_threads)
                                    .map_err(|e| anyhow!("with_intra_threads: {e}"))
                            })
                            .and_then(|b| {
                                b.with_inter_threads(1)
                                    .map_err(|e| anyhow!("with_inter_threads: {e}"))
                            })
                            .and_then(|b| {
                                b.with_memory_pattern(false)
                                    .map_err(|e| anyhow!("with_memory_pattern: {e}"))
                            })
                            .and_then(|mut b| {
                                register_coreml_v1_legacy(dylib_path, &mut b, target_ep)?;
                                Ok(b)
                            })
                            .and_then(|b| {
                                b.with_execution_providers([ep::CPU::default()
                                    .with_arena_allocator(false)
                                    .build()])
                                    .map_err(|e| anyhow!("register CPU fallback: {e}"))
                            })
                            .and_then(|mut b| {
                                b.commit_from_file(onnx_path).map_err(|e| {
                                    anyhow!("commit ONNX session with CoreML V1 '{target_ep}': {e}")
                                })
                            });
                        match try_v1 {
                            Ok(sess) => return Ok((sess, target_ep.to_string())),
                            Err(v1_err) => {
                                eprintln!(
                                    "[kiroku] WARNING: ONNX execution provider '{target_ep}' unavailable or incompatible with {} ({v1_err}); falling back cleanly to CPU.",
                                    onnx_path.display()
                                );
                                let cpu_sess =
                                    Self::build_cpu_session(env, onnx_path, intra_threads)?;
                                return Ok((cpu_sess, format!("cpu (fallback from {target_ep})")));
                            }
                        }
                    }
                    eprintln!(
                        "[kiroku] WARNING: ONNX execution provider '{target_ep}' unavailable or incompatible with {} ({v2_err}); falling back cleanly to CPU.",
                        onnx_path.display()
                    );
                    let cpu_sess = Self::build_cpu_session(env, onnx_path, intra_threads)?;
                    return Ok((cpu_sess, format!("cpu (fallback from {target_ep})")));
                }
            }
        }
        let cpu_sess = Self::build_cpu_session(env, onnx_path, intra_threads)?;
        Ok((cpu_sess, format!("cpu (fallback from {target_ep})")))
    }

    #[allow(clippy::too_many_arguments)]
    fn init_pool(
        model_dir: &Path,
        onnx_filename: &str,
        dylib_path: &Path,
        max_length: usize,
        intra_threads: usize,
        num_sessions: usize,
        configured_ep: &str,
        device_id: i32,
    ) -> Result<OnnxRuntimePool> {
        let env = get_or_init_ort_env(dylib_path)?;

        let mut onnx_path = model_dir.join(onnx_filename);
        if !onnx_path.exists() {
            onnx_path = resolve_onnx_model_path(model_dir, None);
        }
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

        let norm_ep = normalize_execution_provider(configured_ep);
        let target_ep = if norm_ep == "auto" {
            let avail = probe_ort_available_providers(dylib_path);
            resolve_auto_execution_provider(std::env::consts::OS, &avail).to_string()
        } else {
            norm_ep
        };

        let mut sessions = Vec::with_capacity(num_sessions);
        let mut has_token_type_ids = false;
        let mut active_ep = "cpu".to_string();
        for idx in 0..num_sessions {
            let ep_for_slot = if idx == 0 {
                target_ep.as_str()
            } else if active_ep.starts_with("cpu") {
                "cpu"
            } else {
                active_ep.as_str()
            };
            let (session, resolved_ep) = Self::build_session_with_ep(
                env,
                dylib_path,
                &onnx_path,
                intra_threads,
                ep_for_slot,
                device_id,
            )?;
            if idx == 0 {
                active_ep = resolved_ep;
                has_token_type_ids = session
                    .inputs()
                    .iter()
                    .any(|inp| inp.name() == "token_type_ids");
            }
            sessions.push(Mutex::new(OnnxSessionSlot { session }));
        }

        let mut tokenizer = Tokenizer::from_file(&tok_path)
            .map_err(|e| anyhow!("load tokenizer {}: {e}", tok_path.display()))?;
        let _ = tokenizer.with_truncation(Some(TruncationParams {
            max_length,
            ..Default::default()
        }));
        // Disable batch-wide tokenizer padding so we sort by exact token count and pad each
        // dynamic token-budget micro-batch directly into reused buffers.
        tokenizer.with_padding(None);

        Ok(OnnxRuntimePool {
            tokenizer,
            sessions,
            has_token_type_ids,
            active_ep,
        })
    }

    fn pool_and_normalize(
        &self,
        out_data: &[f32],
        out_shape: &[i64],
        attention_mask: &[i64],
        batch_size: usize,
        seq_len: usize,
    ) -> Vec<Vec<f32>> {
        let hidden = if out_shape.len() == 3 {
            out_shape[2] as usize
        } else if out_shape.len() == 2 {
            out_shape[1] as usize
        } else {
            self.dims
        };
        let is_2d = out_shape.len() == 2;
        let out_dims = self.dims.min(hidden);
        let mut batch_vecs = Vec::with_capacity(batch_size);

        for b in 0..batch_size {
            let mut raw = vec![0.0f32; hidden];
            if is_2d {
                let base = b * hidden;
                raw.copy_from_slice(&out_data[base..base + hidden]);
            } else {
                let stride = seq_len * hidden;
                let base = b * stride;
                match self.pooling {
                    PoolingMode::Cls => {
                        raw.copy_from_slice(&out_data[base..base + hidden]);
                    }
                    PoolingMode::Mean | PoolingMode::MeanLayerNorm => {
                        let mask_base = b * seq_len;
                        let mut count = 0.0f32;
                        for t in 0..seq_len {
                            if attention_mask[mask_base + t] != 0 {
                                let tok_slice =
                                    &out_data[base + t * hidden..base + (t + 1) * hidden];
                                for (dst, &val) in raw.iter_mut().zip(tok_slice) {
                                    *dst += val;
                                }
                                count += 1.0;
                            }
                        }
                        if count > 0.0 {
                            let inv = 1.0 / count;
                            for x in &mut raw {
                                *x *= inv;
                            }
                        }
                        if self.pooling == PoolingMode::MeanLayerNorm && !raw.is_empty() {
                            let n = raw.len() as f32;
                            let mean = raw.iter().sum::<f32>() / n;
                            let var = raw.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
                            let inv_std = 1.0 / (var + 1e-12).sqrt();
                            for x in &mut raw {
                                *x = (*x - mean) * inv_std;
                            }
                        }
                    }
                }
            }
            // Optional Matryoshka truncation BEFORE L2 normalization
            raw.truncate(out_dims);
            let norm: f32 = raw.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                let inv = 1.0 / norm;
                for x in &mut raw {
                    *x *= inv;
                }
            }
            batch_vecs.push(raw);
        }
        batch_vecs
    }

    fn run_micro_batch(
        &self,
        session: &mut Session,
        has_token_type_ids: bool,
        encodings: &[tokenizers::Encoding],
        mb_indices: &[usize],
        input_ids: &mut Vec<i64>,
        attention_mask: &mut Vec<i64>,
        token_type_ids: &mut Vec<i64>,
    ) -> Result<Vec<Vec<f32>>> {
        let batch_size = mb_indices.len();
        let seq_len = mb_indices
            .iter()
            .map(|&i| encodings[i].len())
            .max()
            .unwrap_or(0);
        if seq_len == 0 {
            return Ok(vec![vec![0.0f32; self.dims]; batch_size]);
        }
        let total_elems = batch_size * seq_len;
        input_ids.clear();
        input_ids.resize(total_elems, self.pad_id as i64);
        attention_mask.clear();
        attention_mask.resize(total_elems, 0);
        if has_token_type_ids {
            token_type_ids.clear();
            token_type_ids.resize(total_elems, 0);
        }
        for (row, &idx) in mb_indices.iter().enumerate() {
            let enc = &encodings[idx];
            let base = row * seq_len;
            for (c, &id) in enc.get_ids().iter().enumerate() {
                input_ids[base + c] = id as i64;
            }
            for (c, &m) in enc.get_attention_mask().iter().enumerate() {
                attention_mask[base + c] = m as i64;
            }
            if has_token_type_ids {
                for (c, &t) in enc.get_type_ids().iter().enumerate() {
                    token_type_ids[base + c] = t as i64;
                }
            }
        }

        let shape = [batch_size, seq_len];
        let t_ids = TensorRef::from_array_view((shape, input_ids.as_slice()))?;
        let t_mask = TensorRef::from_array_view((shape, attention_mask.as_slice()))?;

        let outputs = if has_token_type_ids {
            let t_type = TensorRef::from_array_view((shape, token_type_ids.as_slice()))?;
            session.run(ort::inputs![
                "input_ids" => t_ids,
                "attention_mask" => t_mask,
                "token_type_ids" => t_type,
            ])?
        } else {
            session.run(ort::inputs![
                "input_ids" => t_ids,
                "attention_mask" => t_mask,
            ])?
        };

        let (out_shape, out_data) = outputs[0].try_extract_tensor::<f32>()?;
        Ok(self.pool_and_normalize(out_data, out_shape, attention_mask, batch_size, seq_len))
    }

    fn embed_raw(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        // Bound tokenization + encoding memory on huge multi-chunk calls (e.g. 128 x 90 KB docs)
        // by processing at most 128 chunks per window while preserving full token-sort efficiency.
        const MAX_EMBED_WINDOW: usize = 128;
        if texts.len() > MAX_EMBED_WINDOW {
            let mut out = Vec::with_capacity(texts.len());
            for win in texts.chunks(MAX_EMBED_WINDOW) {
                out.extend(self.embed_raw_window(win)?);
            }
            return Ok(out);
        }
        self.embed_raw_window(texts)
    }

    fn embed_raw_window(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        // Missing/unloadable assets affect every input alike: report them as fatal.
        let pool = self
            .get_or_init()
            .map_err(|e| embed_err(EmbedErrorKind::Fatal, format!("{e:#}")))?;

        let max_chars = (self.max_length * 8).max(4000);
        let prepared: Vec<String> = texts
            .iter()
            .map(|t| {
                let s = t.trim();
                if s.is_empty() {
                    " ".to_string()
                } else {
                    s.chars().take(max_chars).collect()
                }
            })
            .collect();

        // 1. Tokenize unpadded batch first so we know exact token counts (zero byte-vs-token padding waste).
        let refs: Vec<&str> = prepared.iter().map(String::as_str).collect();
        let encodings = pool
            .tokenizer
            .encode_batch(refs, true)
            .map_err(|e| anyhow!("tokenize batch failed: {e}"))?;

        let total = encodings.len();
        let mut order: Vec<usize> = (0..total).collect();
        if total > 1 {
            order.sort_by_key(|&i| encodings[i].len());
        }

        // 2. Partition into dynamic token-budget micro-batches: pack short turns up to bs=32
        //    to amortize weight reads while strictly capping peak activation RAM on long chunks.
        let token_budget = (self.micro_batch_size * 256).max(self.max_length);
        let max_bs = (self.micro_batch_size * 4).clamp(1, 32);
        let mut micro_batches: Vec<&[usize]> = Vec::new();
        let mut start = 0usize;
        while start < order.len() {
            let mut end = start + 1;
            while end < order.len() && (end - start) < max_bs {
                let next_max_len = encodings[order[end]].len().max(1);
                let next_bs = (end - start) + 1;
                if next_bs * next_max_len > token_budget {
                    break;
                }
                end += 1;
            }
            micro_batches.push(&order[start..end]);
            start = end;
        }

        let mut restored = vec![Vec::new(); total];

        // 3. Execute across 1 session inline (daemon/MCP/single query) or work-stealing across
        //    N independent sessions (LPT longest-first order) for bulk CLI backfill.
        if pool.sessions.len() <= 1 || micro_batches.len() <= 1 {
            let mut slot = pool.sessions[0].lock().map_err(|_| {
                embed_err(EmbedErrorKind::Fatal, "ONNX embedder lock poisoned".into())
            })?;
            let mut input_ids = Vec::new();
            let mut attention_mask = Vec::new();
            let mut token_type_ids = Vec::new();
            for mb in &micro_batches {
                let vecs = self.run_micro_batch(
                    &mut slot.session,
                    pool.has_token_type_ids,
                    &encodings,
                    mb,
                    &mut input_ids,
                    &mut attention_mask,
                    &mut token_type_ids,
                )?;
                for (&orig_idx, v) in mb.iter().zip(vecs) {
                    restored[orig_idx] = v;
                }
            }
            self.touch_used();
            return Ok(restored);
        }

        // Schedule heaviest (longest-sequence) micro-batches first so both sessions finish together.
        micro_batches.reverse();
        let next_mb = std::sync::atomic::AtomicUsize::new(0);
        let worker_count = pool.sessions.len().min(micro_batches.len());
        let worker_results: Vec<Result<Vec<(usize, Vec<f32>)>>> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(worker_count);
            for slot_mutex in pool.sessions.iter().take(worker_count) {
                let mb_ref = &micro_batches;
                let enc_ref = &encodings;
                let next_ref = &next_mb;
                let has_tt = pool.has_token_type_ids;
                handles.push(s.spawn(move || -> Result<Vec<(usize, Vec<f32>)>> {
                    let mut slot = slot_mutex.lock().map_err(|_| {
                        embed_err(EmbedErrorKind::Fatal, "ONNX embedder lock poisoned".into())
                    })?;
                    let mut input_ids = Vec::new();
                    let mut attention_mask = Vec::new();
                    let mut token_type_ids = Vec::new();
                    let mut local_out = Vec::new();
                    loop {
                        let mb_idx = next_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if mb_idx >= mb_ref.len() {
                            break;
                        }
                        let mb = mb_ref[mb_idx];
                        let vecs = self.run_micro_batch(
                            &mut slot.session,
                            has_tt,
                            enc_ref,
                            mb,
                            &mut input_ids,
                            &mut attention_mask,
                            &mut token_type_ids,
                        )?;
                        for (&orig_idx, v) in mb.iter().zip(vecs) {
                            local_out.push((orig_idx, v));
                        }
                    }
                    Ok(local_out)
                }));
            }
            handles
                .into_iter()
                .map(|h| {
                    h.join().unwrap_or_else(|_| {
                        Err(embed_err(
                            EmbedErrorKind::Fatal,
                            "ONNX worker thread panicked".into(),
                        ))
                    })
                })
                .collect()
        });
        for chunk in worker_results {
            for (orig_idx, v) in chunk? {
                restored[orig_idx] = v;
            }
        }
        self.touch_used();
        Ok(restored)
    }
}

impl Embedder for OnnxEmbedder {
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

    fn active_execution_provider(&self) -> Option<String> {
        // Never wake up an idle-unloaded ONNX session purely to report telemetry (Issue #47).
        if let Ok(guard) = self.last_active_ep.lock()
            && let Some(ep) = guard.as_ref()
        {
            return Some(ep.clone());
        }
        Some(self.execution_provider.clone())
    }

    fn unload_if_idle(&self, idle_for: Duration) -> bool {
        if idle_for.is_zero() {
            return false;
        }
        let idle_ms = idle_for.as_millis() as u64;
        let last = self.last_used_ms.load(Ordering::Acquire);
        if last == 0 || self.now_ms().saturating_sub(last) < idle_ms {
            return false;
        }

        let Ok(_init_guard) = self.init_lock.lock() else {
            return false;
        };
        let dropped = {
            let Ok(mut wguard) = self.inner.write() else {
                return false;
            };
            let last_now = self.last_used_ms.load(Ordering::Acquire);
            if last_now == 0 || self.now_ms().saturating_sub(last_now) < idle_ms {
                return false;
            }
            if let Some(ref pool) = *wguard
                && Arc::strong_count(pool) > 1
            {
                // An embed call is actively using the pool; defer unload to the next tick.
                return false;
            }
            let taken = wguard.take();
            if taken.is_some() {
                self.last_used_ms.store(0, Ordering::Release);
            }
            taken
        };
        drop(_init_guard);

        if let Some(pool) = dropped {
            drop(pool);
            release_os_heap_pages();
            return true;
        }
        false
    }

    fn is_session_loaded(&self) -> bool {
        self.inner
            .read()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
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
            let spec = resolve_onnx_spec(config);
            if !OnnxEmbedder::assets_present_for_spec(&mdir, &dylib, Some(spec)) {
                return None;
            }
            if let Err(e) = verify_onnx_checksums(config) {
                eprintln!(
                    "[kiroku] WARNING: {e:#}; refusing to load the ONNX embedder (FTS-only degraded mode)."
                );
                return None;
            }
            let (chunk_chars, _) = chunk_params(config);
            let threads = config.embedding_intra_threads.unwrap_or(2);
            let sessions = config.embedding_sessions.unwrap_or(1);
            // If legacy bge-small dir is in use while config still holds the new default model name,
            // tag stored vectors under the actual loaded model_id so dimensions & model names stay consistent.
            let effective_model = if mdir
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(spec.dir_slug))
            {
                spec.model_id.to_string()
            } else {
                config.embedding_model.clone()
            };
            let prefixes = EmbedPrefixes::resolve(
                &effective_model,
                config.embedding_query_prefix.as_deref(),
                config.embedding_doc_prefix.as_deref(),
            );
            Some(Box::new(
                OnnxEmbedder::from_spec(
                    effective_model,
                    mdir,
                    dylib,
                    spec,
                    config.embedding_dims,
                    chunk_chars,
                    threads,
                )
                .with_num_sessions(sessions)
                .with_execution_provider(
                    &config.embedding_execution_provider,
                    config.embedding_device_id,
                )
                .with_prefixes(prefixes),
            ))
        }
    }
}
