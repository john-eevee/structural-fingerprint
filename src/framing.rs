//! Field framing and streaming BLAKE3 hash wrappers for structural fingerprints.

/// Versioned domain-separation prefix for streaming sequence and quality hashes.
///
/// FASTA and FASTQ sequence/quality digests are raw BLAKE3 hashes over the
/// parse-normalized payload, with no field framing or length prefix, because the
/// payload length is not known until the stream ends. Without a prefix, a
/// sequence digest would be identical to any other raw BLAKE3 of the same bytes
/// (for example [`raw_digest`]) and a FASTQ sequence and quality that happen to
/// contain equal bytes would collide. Each streaming hash therefore starts with
/// this literal ASCII prefix, a domain tag such as `fasta-sequence`, and a NUL
/// terminator, placing each use in its own hash domain.
///
/// The trailing NUL keeps one domain tag from being a prefix of another. This
/// layout is also disjoint from framed hashes: a framed hash begins with a
/// 64-bit big-endian tag length whose first byte is zero for short tags, while
/// this prefix starts with a nonzero ASCII byte. The `v2` version is bumped
/// whenever the streaming normalization or encoding changes, so an old
/// fingerprint cannot silently compare equal to a new one.
///
/// [`raw_digest`]: crate::structural::raw_digest
pub(crate) const STREAMING_DOMAIN_PREFIX: &[u8] = b"viinovi-structural-v2\0";

pub(crate) struct StreamHash(blake3::Hasher);

impl StreamHash {
    pub(crate) fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    pub(crate) fn new_streaming(domain: &[u8]) -> Self {
        let mut hash = Self::new();
        hash.update(STREAMING_DOMAIN_PREFIX);
        hash.update(domain);
        hash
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
