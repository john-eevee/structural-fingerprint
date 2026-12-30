use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Mode, Node, Specification, StreamHash, container, leaf};
use crate::structural_index::{Index, Parent};
use std::io::{self, BufRead};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// Read a header or separator; both are permitted to carry a complete title.
fn title_line(
    reader: &mut dyn BufRead,
    line: &mut Vec<u8>,
    token: Option<&CancellationToken>,
) -> io::Result<bool> {
    cancel::check(token)?;
    line.clear();
    if reader.read_until(b'\n', line)? == 0 {
        return Ok(false);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    Ok(true)
}

fn peek(reader: &mut dyn BufRead, token: Option<&CancellationToken>) -> io::Result<Option<u8>> {
    loop {
        cancel::check(token)?;
        match reader.fill_buf() {
            Ok(chunk) => return Ok(chunk.first().copied()),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

// Stream a single LF/CRLF-delimited line, without retaining the line itself.
// A CR at the end of a buffer is held pending until the next byte arrives.
fn stream_line(
    reader: &mut dyn BufRead,
    token: Option<&CancellationToken>,
    mut consume: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<bool> {
    let mut seen = false;
    let mut pending_cr = false;
    loop {
        cancel::check(token)?;
        let chunk = match reader.fill_buf() {
            Ok(chunk) => chunk,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if chunk.is_empty() {
            if pending_cr {
                return Err(invalid("FASTQ contains a lone carriage return"));
            }
            return Ok(seen);
        }
        seen = true;
        let newline = chunk.iter().position(|&byte| byte == b'\n');
        let end = newline.unwrap_or(chunk.len());
        let mut data = &chunk[..end];
        if pending_cr && newline != Some(0) {
            return Err(invalid("FASTQ contains a lone carriage return"));
        }
        pending_cr = false;
        if data.last() == Some(&b'\r') {
            data = &data[..data.len() - 1];
            pending_cr = newline.is_none();
        }
        consume(data)?;
        reader.consume(end + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(true);
        }
    }
}

fn component(spec: Specification, kind: Kind, identity: &str, fields: &[&[u8]]) -> Node {
    let mut node = leaf(spec, kind, fields);
    identity.clone_into(&mut node.identity);
    node
}

struct ReadParts {
    identity: String,
    title: Option<String>,
    sequence: Vec<u8>,
    quality: Vec<u8>,
}

impl ReadParts {
    fn into_node(self, spec: Specification) -> Node {
        let mut children = Vec::with_capacity(3);
        if let Some(title) = self.title {
            children.push(component(
                spec,
                Kind::ReadHeader,
                "header",
                &[title.as_bytes()],
            ));
        }
        children.push(component(
            spec,
            Kind::ReadSequence,
            "sequence",
            &[&self.sequence],
        ));
        children.push(component(
            spec,
            Kind::ReadQuality,
            "quality",
            &[&self.quality],
        ));
        let mut read = container(spec, Kind::Read, children);
        read.identity = self.identity;
        read
    }
}

fn read_record(
    reader: &mut dyn BufRead,
    spec: Specification,
    header: &[u8],
    token: Option<&CancellationToken>,
) -> io::Result<ReadParts> {
    let title = header
        .strip_prefix(b"@")
        .ok_or_else(|| invalid("FASTQ record must start with @"))?;
    let title = std::str::from_utf8(title).map_err(|_| invalid("FASTQ header is not UTF-8"))?;
    let id = title
        .split_ascii_whitespace()
        .next()
        .ok_or_else(|| invalid("empty FASTQ identifier"))?;
    if title
        .bytes()
        .any(|byte| byte.is_ascii_control() && byte != b'\t')
    {
        return Err(invalid("invalid control character in FASTQ header"));
    }

    let mut sequence = StreamHash::new();
    sequence.update(b"viinovi-structural-v2\0fastq-sequence\0");
    let mut length = 0usize;
    let mut sequence_line = false;
    loop {
        cancel::check(token)?;
        match peek(reader, token)? {
            Some(b'+') => break,
            None => return Err(invalid("FASTQ is missing its quality separator")),
            Some(_) => {}
        }
        sequence_line = stream_line(reader, token, |bytes| {
            if bytes.iter().any(|byte| {
                !byte.is_ascii_alphabetic() && !matches!(byte, b'*' | b'-' | b'.' | b'?')
            }) {
                return Err(invalid("invalid FASTQ sequence character"));
            }
            length = length
                .checked_add(bytes.len())
                .ok_or_else(|| invalid("FASTQ sequence length overflow"))?;
            sequence.update(bytes);
            Ok(())
        })?;
    }
    if !sequence_line {
        return Err(invalid("FASTQ is missing its sequence line"));
    }
    let mut separator = Vec::new();
    title_line(reader, &mut separator, token)?;
    if separator.len() > 1 && separator[1..] != *title.as_bytes() {
        return Err(invalid("FASTQ separator title differs from header"));
    }

    let mut quality = StreamHash::new();
    quality.update(b"viinovi-structural-v2\0fastq-quality\0");
    let mut remaining = length;
    loop {
        cancel::check(token)?;
        let read = stream_line(reader, token, |bytes| {
            if bytes.iter().any(|byte| !(33..=126).contains(byte)) {
                return Err(invalid("invalid FASTQ quality character"));
            }
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or_else(|| invalid("FASTQ quality is longer than sequence"))?;
            quality.update(bytes);
            Ok(())
        })?;
        if !read {
            return Err(invalid("FASTQ quality is shorter than sequence or missing"));
        }
        if remaining == 0 {
            break;
        }
    }

    Ok(ReadParts {
        identity: id.to_owned(),
        title: (spec.mode != Mode::ReadMultiset).then(|| title.to_owned()),
        sequence: sequence.finish(),
        quality: quality.finish(),
    })
}

pub(crate) fn parse(
    reader: &mut dyn BufRead,
    spec: Specification,
    threshold: Option<usize>,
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
    let mut header = Vec::new();
    while title_line(reader, &mut header, token)? {
        cancel::check(token)?;
        pipeline.push(
            parent,
            ordinal,
            read_record(reader, spec, &header, token)?.into_node(spec),
        )?;
        ordinal += 1;
    }
    if ordinal == 0 {
        return Err(invalid("FASTQ contains no records"));
    }
    pipeline.close(root, Kind::Array, None, 0, "")?;
    pipeline.finish()
}
