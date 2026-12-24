//! Cooperative cancellation for fingerprinting operations.

use std::{
    fmt, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// A thread-safe, cloneable cancellation flag for fingerprinting.
///
/// A token is created in the non-cancelled state and remains cancelled once
/// [`cancel`](Self::cancel) is called. Clones share the same flag, so any
/// clone can request cancellation from another thread.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Create a new token in the non-cancelled state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation. This operation is idempotent and thread-safe.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Return whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Return a cancellation error if cancellation has been requested.
    ///
    /// # Errors
    /// Returns an error containing [`Cancelled`] when the token is cancelled.
    pub fn check(&self) -> io::Result<()> {
        if self.is_cancelled() {
            Err(cancelled_error())
        } else {
            Ok(())
        }
    }
}

/// Marker error stored inside the [`io::Error`] returned by cancelled work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("fingerprinting cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Return whether an I/O error represents cooperative cancellation.
#[must_use]
pub fn is_cancelled_error(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|source| source_is_cancelled(source as &(dyn std::error::Error + 'static)))
}

fn source_is_cancelled(source: &(dyn std::error::Error + 'static)) -> bool {
    if source.downcast_ref::<Cancelled>().is_some() {
        return true;
    }
    if let Some(error) = source.downcast_ref::<io::Error>() {
        return error.get_ref().is_some_and(|source| {
            source_is_cancelled(source as &(dyn std::error::Error + 'static))
        });
    }
    source.source().is_some_and(source_is_cancelled)
}

pub(crate) fn cancelled_error() -> io::Error {
    io::Error::other(Cancelled)
}

pub(crate) fn check(token: Option<&CancellationToken>) -> io::Result<()> {
    token.map_or(Ok(()), CancellationToken::check)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_cancellation_and_error_is_recognizable() {
        let token = CancellationToken::new();
        let clone = token.clone();
        assert!(!token.is_cancelled());
        assert!(token.check().is_ok());

        clone.cancel();
        assert!(token.is_cancelled());
        let error = token.check().unwrap_err();
        assert!(is_cancelled_error(&error));
        let wrapped = io::Error::new(io::ErrorKind::InvalidData, error);
        assert!(is_cancelled_error(&wrapped));
        assert!(!is_cancelled_error(&io::Error::other("not cancellation")));
    }
}
