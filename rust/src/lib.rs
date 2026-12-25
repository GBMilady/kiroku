//! Kiroku (記録) — Local-first, multi-lineage 3-tier autobiographical memory engine,
//! shared Unix-socket daemon, SIMD vector search, multi-harness extractor & 3-2-1 backup/restore.

pub mod backup;
pub mod brief;
pub mod chronicle_rpc;
pub mod config;
pub mod daemon;
pub mod embedder;
pub mod extractor;
pub mod http_mcp;
pub mod integrity;
pub mod mcp;
pub mod models;
pub mod reranker;
pub mod rigor;
pub mod setup;
pub mod storage;
