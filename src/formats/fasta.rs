use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Mode, Node, Specification, StreamHash, leaf};
use crate::structural_index::{Index, Parent};
use std::io::{self, BufRead};

struct Record {
    header: Vec<u8>,
    sequence: StreamHash,
    buffer: Vec<u8>,
    parallel: bool,
}

const PARALLEL_CHUNK: usize = 1024 * 1024;

impl Record {
    fn new(parallel: bool) -> Self {
        let mut sequence = StreamHash::new();
        sequence.update(b"viinovi-structural-v2\0fasta-sequence\0");
        Self {
            header: Vec::new(),
            sequence,
            buffer: Vec::new(),
            parallel,
        }
    }

    fn update(&mut self, mut bytes: &[u8], token: Option<&CancellationToken>) -> io::Result<()> {
        while !bytes.is_empty() {
            cancel::check(token)?;
            let count = bytes.len().min(PARALLEL_CHUNK - self.buffer.len());
            self.buffer.extend_from_slice(&bytes[..count]);
            bytes = &bytes[count..];
            if self.buffer.len() == PARALLEL_CHUNK {
                cancel::check(token)?;
                if self.parallel {
                    self.sequence.update_parallel(&self.buffer);
                } else {
                    self.sequence.update(&self.buffer);
                }
                cancel::check(token)?;
                self.buffer.clear();
            }
        }
        Ok(())
    }

    fn finish(mut self, spec: Specification) -> io::Result<Node> {
        let header =
            std::str::from_utf8(&self.header).map_err(|_| invalid("FASTA header is not UTF-8"))?;
        let id = header
            .split_ascii_whitespace()
            .next()
            .ok_or_else(|| invalid("empty FASTA identifier"))?;
        if header
            .bytes()
            .any(|byte| byte.is_ascii_control() && byte != b'\t')
        {
            return Err(invalid("invalid control character in FASTA header"));
        }
        if !self.buffer.is_empty() {
            self.sequence.update(&self.buffer);
        }
        let digest = self.sequence.finish();
        let mut node = if spec.mode == Mode::SequenceMultiset {
            leaf(spec, Kind::Record, &[&digest])
        } else {
            leaf(spec, Kind::Record, &[header.as_bytes(), &digest])
        };
        id.clone_into(&mut node.identity);
        Ok(node)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn parse(
    reader: &mut dyn BufRead,
    spec: Specification,
    threshold: Option<usize>,
    parallel: bool,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = pipeline.open(
        None,
        0,
        Node {
            identity: String::new(),
            kind: Kind::Array,
            digest: Vec::new(),
            children: Vec::new(),
        },
    )?;
    let parent = Parent {
        id: root,
        kind: Kind::Array,
    };
    let mut ordinal = 0;
    let mut record: Option<Record> = None;
    let mut at_start = true;
    let mut header = false;
    loop {
        cancel::check(token)?;
        let chunk = match reader.fill_buf() {
            Ok(chunk) => chunk,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if chunk.is_empty() {
            break;
        }
        let length = chunk.len();
        for mut part in chunk.split_inclusive(|&byte| byte == b'\n') {
            cancel::check(token)?;
            if at_start && part.first() == Some(&b'>') {
                if let Some(previous) = record.take() {
                    pipeline.push(parent, ordinal, previous.finish(spec)?)?;
                    ordinal += 1;
                }
                record = Some(Record::new(parallel));
                header = true;
                part = &part[1..];
            }
            let ended = part.last() == Some(&b'\n');
            if ended {
                part = &part[..part.len() - 1];
            }
            if let Some(current) = record.as_mut() {
                if header {
                    current.header.extend_from_slice(part);
                    if ended && current.header.last() == Some(&b'\r') {
                        current.header.pop();
                    }
                } else {
                    for segment in part.split(|&byte| byte == b'\r') {
                        if segment.iter().any(|byte| {
                            !byte.is_ascii_alphabetic()
                                && !matches!(byte, b'*' | b'-' | b'.' | b'?')
                        }) {
                            return Err(invalid("invalid FASTA sequence character"));
                        }
                        current.update(segment, token)?;
                    }
                }
            } else if part.iter().any(|&byte| byte != b'\r') {
                return Err(invalid("FASTA sequence before first header"));
            }
            at_start = ended;
            if ended {
                header = false;
            }
        }
        reader.consume(length);
    }
    if let Some(last) = record {
        pipeline.push(parent, ordinal, last.finish(spec)?)?;
        ordinal += 1;
    }
    if ordinal == 0 {
        return Err(invalid("FASTA contains no records"));
    }
    pipeline.close(root, Kind::Array, None, 0, "")?;
    pipeline.finish()
}
