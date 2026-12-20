//! Fingerprinting library

pub(crate) mod digest;

pub use digest::DigestError;

/// FASTA format operations
pub mod fasta;
/// Files support library.
pub mod files;
/// Hasher support library.
pub mod hasher;
/// JSON digest support.
pub mod json;

/// Versioned structural fingerprints and comparisons.
pub mod structural;

mod structural_fasta;
mod structural_json;

mod merkle_trie;

mod json_index;
