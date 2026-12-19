//! Fingerprinting library

pub(crate) mod digest;

pub use digest::{Algorithm, DigestData, DigestError, DigestFlags};

/// FASTA format operations
pub mod fasta;
