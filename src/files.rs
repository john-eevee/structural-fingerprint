use crate::cancel::{self, CancellationToken};
use flate2::read::MultiGzDecoder;
use std::fs::File;
use std::io;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::PathBuf;

/// A source of the file
pub(crate) enum Source {
    /// A path to the resource.
    Path(PathBuf),
    /// The resource contents as a bufread.
    Reader(Box<dyn BufRead>),
    /// The bytes of the content.
    Bytes(Vec<u8>),
}

/// Gzip magic bytes (`1f 8b`).
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

impl Source {
    pub fn open(self, token: Option<&CancellationToken>) -> io::Result<Box<dyn BufRead>> {
        cancel::check(token)?;
        match self {
            Source::Path(path) => {
                let file = File::open(path)?;
                Self::decoded(file, token)
            }
            Source::Reader(reader) => Self::decoded(reader, token),
            Source::Bytes(bytes) => Self::decoded(Cursor::new(bytes), token),
        }
    }

    fn decoded(
        mut reader: impl Read + 'static,
        token: Option<&CancellationToken>,
    ) -> io::Result<Box<dyn BufRead>> {
        cancel::check(token)?;
        let mut prefix = [0u8; 2];
        let mut filled = 0;
        while filled < prefix.len() {
            cancel::check(token)?;
            match reader.read(&mut prefix[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        let prefix = prefix[..filled].to_vec();
        let is_gzip = prefix.starts_with(&GZIP_MAGIC);
        let replay = Cursor::new(prefix).chain(reader);
        let decoded: Box<dyn BufRead> = if is_gzip {
            Box::new(BufReader::new(MultiGzDecoder::new(replay)))
        } else {
            Box::new(BufReader::new(replay))
        };
        if token.is_some() {
            Ok(Box::new(CancellableReader {
                inner: decoded,
                token: token.cloned(),
            }))
        } else {
            Ok(decoded)
        }
    }
}

struct CancellableReader {
    inner: Box<dyn BufRead>,
    token: Option<CancellationToken>,
}

impl Read for CancellableReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        cancel::check(self.token.as_ref())?;
        self.inner.read(buffer)
    }
}

impl BufRead for CancellableReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        cancel::check(self.token.as_ref())?;
        self.inner.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.inner.consume(amount);
    }
}

pub(crate) fn copy_cancellable(
    reader: &mut impl Read,
    writer: &mut impl Write,
    token: Option<&CancellationToken>,
) -> io::Result<u64> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        cancel::check(token)?;
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(count) => {
                writer.write_all(&buffer[..count])?;
                total = total.saturating_add(count as u64);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}
