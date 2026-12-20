use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    io,
};

use crate::fasta::FastaError;

/// Errors produced while digesting input, across all supported formats.
#[derive(Debug)]
pub enum DigestError {
    /// Failed to read from the input.
    IOError(io::Error),
    /// Failed to digest FASTA input.
    Fasta(FastaError),
}

impl Display for DigestError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IOError(err) => write!(f, "failed to read input: {err}"),
            Self::Fasta(err) => write!(f, "failed to digest FASTA input: {err}"),
        }
    }
}

impl Error for DigestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::IOError(err) => Some(err),
            Self::Fasta(err) => Some(err),
        }
    }
}

impl From<io::Error> for DigestError {
    fn from(err: io::Error) -> Self {
        Self::IOError(err)
    }
}

impl From<FastaError> for DigestError {
    fn from(err: FastaError) -> Self {
        Self::Fasta(err)
    }
}
