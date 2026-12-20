use crate::structural::{Kind, Manifest, Mode, Node, Specification, StreamHash, container, leaf};
use std::io::{self, BufRead};

struct Record {
    header: Vec<u8>,
    sequence: StreamHash,
}

impl Record {
    fn new(spec: Specification) -> Self {
        let mut sequence = StreamHash::new(spec.algorithm);
        sequence.update(b"stemma-structural-v2\0fasta-sequence\0");
        Self {
            header: Vec::new(),
            sequence,
        }
    }

    fn finish(self, spec: Specification) -> io::Result<Node> {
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

pub(crate) fn parse(reader: &mut dyn BufRead, spec: Specification) -> io::Result<Manifest> {
    let mut records = Vec::new();
    let mut record: Option<Record> = None;
    let mut at_start = true;
    let mut header = false;
    loop {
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
            if at_start && part.first() == Some(&b'>') {
                if let Some(previous) = record.take() {
                    records.push(previous.finish(spec)?);
                }
                record = Some(Record::new(spec));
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
                        current.sequence.update(segment);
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
        records.push(last.finish(spec)?);
    }
    if records.is_empty() {
        return Err(invalid("FASTA contains no records"));
    }
    Ok(Manifest::new(spec, container(spec, Kind::Fasta, records)))
}
