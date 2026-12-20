use std::fs::File;
use std::io;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::PathBuf;
use flate2::read::MultiGzDecoder;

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
    pub fn open(self) -> io::Result<Box<dyn BufRead>> {
        match self {
            Source::Path(path) => {
                let file = File::open(path)?;
                Self::decoded(file)
            }
            Source::Reader(reader) => Self::decoded(reader),
            Source::Bytes(bytes) => Self::decoded(Cursor::new(bytes)),
        }
    }

    fn decoded(mut reader: impl Read + 'static) -> io::Result<Box<dyn BufRead>> {
        let mut prefix = [0u8; 2];
        let mut filled = 0;
        while filled < prefix.len() {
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
        if is_gzip {
            Ok(Box::new(BufReader::new(MultiGzDecoder::new(replay))))
        } else {
            Ok(Box::new(BufReader::new(replay)))
        }
    }

}
