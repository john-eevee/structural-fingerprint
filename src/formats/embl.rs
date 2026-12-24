use super::{
    invalid,
    nodes::{open, string},
};
use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Specification};
use crate::structural_index::{Index, Parent};
use std::io;

pub(super) fn embl(
    reader: impl io::BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Array)?;
    let mut record: Option<Parent> = None;
    let mut sections: Option<Parent> = None;
    let mut section_count = 0;
    let mut record_count = 0;
    let mut sequence = blake3::Hasher::new();
    let mut in_sequence = false;
    for line in reader.lines() {
        cancel::check(token)?;
        let line = line?;
        if line == "//" {
            let (Some(record_parent), Some(sections_parent)) = (record.take(), sections.take())
            else {
                return Err(invalid("empty EMBL record"));
            };
            pipeline.close(
                sections_parent.id,
                sections_parent.kind,
                Some(record_parent),
                0,
                "sections",
            )?;
            pipeline.push(
                record_parent,
                1,
                string(
                    spec,
                    "sequence_blake3",
                    sequence.finalize().to_hex().as_str(),
                ),
            )?;
            pipeline.close(
                record_parent.id,
                record_parent.kind,
                Some(root),
                record_count,
                &record_count.to_string(),
            )?;
            sequence.reset();
            in_sequence = false;
            record_count += 1;
            section_count = 0;
        } else if in_sequence {
            for byte in line.bytes() {
                if byte.is_ascii_alphabetic() {
                    sequence.update(&[byte.to_ascii_uppercase()]);
                } else if !byte.is_ascii_whitespace() && !byte.is_ascii_digit() {
                    return Err(invalid("invalid EMBL sequence character"));
                }
            }
        } else if !line.is_empty() {
            if record.is_none() {
                if !line.starts_with("ID ") {
                    return Err(invalid("EMBL record must begin with ID"));
                }
                let parent = open(
                    &mut pipeline,
                    Some(root),
                    record_count,
                    &record_count.to_string(),
                    Kind::Object,
                )?;
                sections = Some(open(
                    &mut pipeline,
                    Some(parent),
                    0,
                    "sections",
                    Kind::Array,
                )?);
                record = Some(parent);
            }
            let value = if line.starts_with("SQ ") {
                in_sequence = true;
                line.split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                line.trim_end().to_owned()
            };
            let parent = sections.ok_or_else(|| invalid("missing EMBL sections"))?;
            pipeline.push(
                parent,
                section_count,
                string(spec, section_count.to_string(), &value),
            )?;
            section_count += 1;
        }
    }
    if record.is_some() || record_count == 0 {
        return Err(invalid("unterminated or empty EMBL input"));
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}
