//! Fingerprinting library

/// Cooperative cancellation support.
pub mod cancel;
/// Files support library.
pub mod files;
/// Structural fingerprints and comparisons.
pub mod structural;

/// Unified format-aware fingerprinting API.
pub mod formats;

mod aggregation;
mod framing;
mod index_pipeline;
mod merkle_trie;
mod model;
mod structural_index;

pub use cancel::{CancellationToken, Cancelled, is_cancelled_error};
