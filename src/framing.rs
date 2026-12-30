//! Field framing and streaming BLAKE3 hash wrappers for structural fingerprints.

pub(crate) struct StreamHash(blake3::Hasher);

impl StreamHash {
    pub(crate) fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub(crate) fn update_parallel(&mut self, bytes: &[u8]) {
        self.0.update_rayon(bytes);
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.0.finalize().as_bytes().to_vec()
    }
}

pub(crate) struct FramedHash(StreamHash);

impl FramedHash {
    pub(crate) fn new(tag: &[u8]) -> Self {
        let mut hash = Self(StreamHash::new());
        hash.push(tag);
        hash
    }

    pub(crate) fn push(&mut self, field: &[u8]) {
        self.0.update(&(field.len() as u64).to_be_bytes());
        self.0.update(field);
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.0.finish()
    }
}

pub(crate) fn framed_hash<'a>(tag: &[u8], fields: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut hash = FramedHash::new(tag);
    for field in fields {
        hash.push(field);
    }
    hash.finish()
}

/// Encode digest bytes as lowercase hexadecimal.
#[must_use]
pub fn hex_digest(digest: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut result = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(result, "{byte:02x}");
    }
    result
}
