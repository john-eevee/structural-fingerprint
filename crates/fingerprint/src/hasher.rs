use sha2::{Digest, Sha512};

/// Digest bytes produced by a hash function.
pub type DigestData = Vec<u8>;

/// A streaming hash function.
pub(crate) trait Hasher {
    /// Feeds `data` into the hash state.
    fn update(&mut self, data: &[u8]);

    /// Consumes the state and returns the digest bytes.
    #[must_use]
    fn finalize(self) -> DigestData;
}

/// Adapter that implements [`Hasher`] with BLAKE3.
#[derive(Debug, Default)]
pub(crate) struct Blake3Hasher(blake3::Hasher);

impl Blake3Hasher {
    /// Creates a new BLAKE3 hash state.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    pub(crate) fn update_parallel(&mut self, data: &[u8]) {
        self.0.update_rayon(data);
    }
}

impl Hasher for Blake3Hasher {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finalize(self) -> DigestData {
        self.0.finalize().as_bytes().to_vec()
    }
}

/// Adapter that implements [`Hasher`] with SHA-512.
#[derive(Debug, Default)]
pub(crate) struct Sha512Hasher(Sha512);

impl Sha512Hasher {
    /// Creates a new SHA-512 hash state.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self(Sha512::new())
    }
}

impl Hasher for Sha512Hasher {
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn finalize(self) -> DigestData {
        self.0.finalize().to_vec()
    }
}

/// Hashing algorithm selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Algorithm {
    /// SHA-512.
    SHA512,
    /// BLAKE3.
    Blake3,
}

#[cfg(test)]
mod tests {
    use crate::hasher::{Blake3Hasher, Hasher, Sha512Hasher};
    use sha2::{Digest, Sha512};

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write as _;

        bytes.iter().fold(String::new(), |mut out, byte| {
            write!(out, "{byte:02x}").expect("writing to a String cannot fail");
            out
        })
    }
    #[test]
    fn sha512_abc_matches_known_vector() {
        let mut hasher = Sha512Hasher::new();
        hasher.update(b"ab");
        hasher.update(b"c");
        assert_eq!(
            hex(&hasher.finalize()),
            "ddaf35a193617abacc417349ae204131\
             12e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd\
             454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    #[test]
    fn blake3_abc_matches_known_vector() {
        let mut hasher = Blake3Hasher::new();
        hasher.update(b"ab");
        hasher.update(b"c");
        assert_eq!(
            hex(&hasher.finalize()),
            "6437b3ac38465133ffb63b75273a8db5\
             48c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn blake3_matches_one_shot() {
        let mut hasher = Blake3Hasher::new();
        hasher.update(b"hello ");
        hasher.update(b"world");
        assert_eq!(
            hasher.finalize(),
            blake3::hash(b"hello world").as_bytes().to_vec()
        );
    }

    #[test]
    fn sha512_matches_one_shot() {
        let mut hasher = Sha512Hasher::new();
        hasher.update(b"hello ");
        hasher.update(b"world");
        assert_eq!(hasher.finalize(), Sha512::digest(b"hello world").to_vec());
    }
}
