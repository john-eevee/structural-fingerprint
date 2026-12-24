use super::{
    invalid,
    nodes::{open, optional_string, string, string_array},
};
use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Format, Kind, Specification, container};
use crate::structural_index::Index;
use std::io;

#[allow(clippy::too_many_lines)] // Native feature columns and validation in one parser.
pub(super) fn annotation(
    mut reader: impl io::BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let format = spec.format;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    let directives = open(&mut pipeline, Some(root), 0, "directives", Kind::Array)?;
    let records = open(&mut pipeline, Some(root), 2, "records", Kind::Array)?;
    let mut directive_count = 0;
    let mut record_count = 0;
    let mut embedded_fasta = None;
    let mut line = String::new();
    let mut line_number = 0;
    loop {
        cancel::check(token)?;
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        line_number += 1;
        let line = line.strip_suffix('\n').map_or(line.as_str(), |line| {
            line.strip_suffix('\r').unwrap_or(line)
        });
        if line.is_empty() {
            continue;
        }
        if line == "##FASTA" && format == Format::Gff3 {
            use crate::structural::Mode;
            let fasta_spec = Specification::new(Format::Fasta, Mode::Structural);
            let digest =
                super::fasta::parse(&mut reader, fasta_spec, threshold, false, workers, token)?
                    .complete()?
                    .into_digest();
            embedded_fasta = Some(crate::structural::hex_digest(&digest));
            break;
        }
        if line.starts_with('#') {
            if line.starts_with("##") {
                pipeline.push(
                    directives,
                    directive_count,
                    string(spec, directive_count.to_string(), line),
                )?;
                directive_count += 1;
            }
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        let valid_count = match format {
            Format::Bed => (3..=12).contains(&fields.len()),
            _ => fields.len() == 9,
        };
        if !valid_count {
            return Err(invalid(format!(
                "invalid field count at line {line_number}"
            )));
        }
        let (start, end) = if format == Format::Bed {
            (fields[1], fields[2])
        } else {
            (fields[3], fields[4])
        };
        let start: u64 = start.parse().map_err(invalid)?;
        let end: u64 = end.parse().map_err(invalid)?;
        if start > end || (format != Format::Bed && start == 0) {
            return Err(invalid(format!("invalid interval at line {line_number}")));
        }
        let mut record = Vec::new();
        let names: &[&str] = if format == Format::Bed {
            &[
                "chrom",
                "start",
                "end",
                "name",
                "score",
                "strand",
                "thickStart",
                "thickEnd",
                "itemRgb",
                "blockCount",
                "blockSizes",
                "blockStarts",
            ]
        } else {
            &[
                "seqid",
                "source",
                "type",
                "start",
                "end",
                "score",
                "strand",
                "phase",
                "attributes",
            ]
        };
        for (name, field) in names.iter().zip(fields) {
            let node = if *name == "attributes" {
                let attributes = if format == Format::Gff3 {
                    gff_attributes(field)?
                } else {
                    gtf_attributes(field)?
                };
                let children = attributes
                    .iter()
                    .map(|(key, values)| string_array(spec, key, values.iter().map(String::as_str)))
                    .collect();
                let mut node = container(spec, Kind::Object, children);
                node.identity = (*name).into();
                node
            } else {
                string(spec, *name, field)
            };
            record.push(node);
        }
        record.sort_by(|a, b| a.identity.cmp(&b.identity));
        let mut record = container(spec, Kind::Object, record);
        record.identity = record_count.to_string();
        pipeline.push(records, record_count, record)?;
        record_count += 1;
    }
    pipeline.close(directives.id, directives.kind, Some(root), 0, "directives")?;
    let embedded = optional_string(spec, "embedded_fasta", embedded_fasta.as_deref());
    pipeline.push(root, 1, embedded)?;
    pipeline.close(records.id, records.kind, Some(root), 2, "records")?;
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

fn gff_attributes(field: &str) -> io::Result<std::collections::BTreeMap<String, Vec<String>>> {
    fn decode(value: &str) -> io::Result<String> {
        let mut result = Vec::new();
        let mut bytes = value.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'%' {
                let high = bytes.next().and_then(|b| char::from(b).to_digit(16));
                let low = bytes.next().and_then(|b| char::from(b).to_digit(16));
                let (Some(high), Some(low)) = (high, low) else {
                    return Err(invalid("invalid GFF3 percent escape"));
                };
                result.push(u8::try_from(high * 16 + low).map_err(invalid)?);
            } else {
                result.push(byte);
            }
        }
        String::from_utf8(result).map_err(invalid)
    }
    let mut attributes = std::collections::BTreeMap::new();
    if field == "." {
        return Ok(attributes);
    }
    for entry in field.split(';').filter(|entry| !entry.is_empty()) {
        let (key, value) = entry
            .split_once('=')
            .ok_or_else(|| invalid("invalid GFF3 attribute"))?;
        let key = decode(key)?;
        let values = value
            .split(',')
            .map(decode)
            .collect::<io::Result<Vec<_>>>()?;
        if attributes.insert(key, values).is_some() {
            return Err(invalid("duplicate GFF3 attribute"));
        }
    }
    Ok(attributes)
}

fn gtf_attributes(field: &str) -> io::Result<std::collections::BTreeMap<String, Vec<String>>> {
    let mut attributes: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    if field == "." {
        return Ok(attributes);
    }
    let mut chars = field.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let key: String = chars.by_ref().take_while(|c| !c.is_whitespace()).collect();
        if key.is_empty() {
            return Err(invalid("missing GTF attribute name"));
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let mut value = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => {
                        value.push(chars.next().ok_or_else(|| invalid("invalid GTF escape"))?);
                    }
                    Some(c) => value.push(c),
                    None => return Err(invalid("unterminated GTF attribute")),
                }
            }
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            if chars.next() != Some(';') {
                return Err(invalid("missing GTF attribute terminator"));
            }
        } else {
            let mut terminated = false;
            for c in chars.by_ref() {
                if c == ';' {
                    terminated = true;
                    break;
                }
                value.push(c);
            }
            if !terminated {
                return Err(invalid("missing GTF attribute terminator"));
            }
            let start = value.len() - value.trim_start().len();
            value.truncate(value.trim_end().len().max(start));
            value.drain(..start);
        }
        attributes.entry(key).or_default().push(value);
    }
    Ok(attributes)
}
