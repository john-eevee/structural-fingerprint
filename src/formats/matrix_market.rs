use super::{
    invalid,
    nodes::{open, string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    index_pipeline::Pipeline,
    structural::{Kind, Specification, hex_digest},
    structural_index::Index,
};
use std::{
    collections::VecDeque,
    io::{self, BufRead},
};

#[allow(clippy::too_many_lines)] // Matrix header, dimensions and payload share the token stream.
pub(super) fn parse(
    mut reader: impl BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    cancel::check(token)?;
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(invalid("missing Matrix Market header"));
    }
    let header: Vec<_> = line
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    if header.len() != 5
        || header[0] != "%%matrixmarket"
        || header[1] != "matrix"
        || !matches!(header[2].as_str(), "coordinate" | "array")
        || !matches!(
            header[3].as_str(),
            "real" | "integer" | "complex" | "pattern"
        )
        || !matches!(
            header[4].as_str(),
            "general" | "symmetric" | "skew-symmetric" | "hermitian"
        )
    {
        return Err(invalid("unsupported Matrix Market header"));
    }
    let mut tokens = Tokens {
        reader,
        pending: VecDeque::new(),
    };
    let mut number = || -> io::Result<u64> {
        tokens
            .next()?
            .ok_or_else(|| invalid("missing Matrix Market dimension"))?
            .parse()
            .map_err(invalid)
    };
    let rows = number()?;
    let columns = number()?;
    if header[4] != "general" && rows != columns {
        return Err(invalid("symmetric matrices must be square"));
    }
    let count = if header[2] == "coordinate" {
        number()?
    } else if header[4] == "general" {
        rows.checked_mul(columns)
            .ok_or_else(|| invalid("matrix size overflow"))?
    } else {
        let n = u128::from(rows);
        let adjacent = if header[4] == "skew-symmetric" {
            n.saturating_sub(1)
        } else {
            n + 1
        };
        u64::try_from(n * adjacent / 2).map_err(|_| invalid("matrix size overflow"))?
    };
    if header[2] == "array" && header[3] == "pattern" {
        return Err(invalid("pattern arrays are unsupported"));
    }
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    let kind = if header[2] == "coordinate" {
        Kind::Multiset
    } else {
        Kind::Array
    };
    let entries = open(&mut pipeline, Some(root), 1, "entries", kind)?;
    for ordinal in 0..count {
        cancel::check(token)?;
        let mut entry = Vec::new();
        if header[2] == "coordinate" {
            let row: u64 = tokens
                .next()?
                .ok_or_else(|| invalid("missing row"))?
                .parse()
                .map_err(invalid)?;
            let column: u64 = tokens
                .next()?
                .ok_or_else(|| invalid("missing column"))?
                .parse()
                .map_err(invalid)?;
            if row == 0 || row > rows || column == 0 || column > columns {
                return Err(invalid("matrix coordinate out of bounds"));
            }
            entry.extend([row.to_string(), column.to_string()]);
        }
        let components = match header[3].as_str() {
            "pattern" => 0,
            "complex" => 2,
            _ => 1,
        };
        for _ in 0..components {
            let token = tokens
                .next()?
                .ok_or_else(|| invalid("missing matrix value"))?;
            let value = if header[3] == "integer" {
                token.parse::<i64>().map_err(invalid)?.to_string()
            } else {
                token.parse::<f64>().map_err(invalid)?.to_bits().to_string()
            };
            entry.push(value);
        }
        let ordinal = usize::try_from(ordinal).map_err(invalid)?;
        let mut entry = string_array(spec, ordinal.to_string(), entry.iter().map(String::as_str));
        if kind == Kind::Multiset {
            entry.identity = hex_digest(&entry.digest);
        }
        pipeline.push(entries, ordinal, entry)?;
    }
    if tokens.next()?.is_some() {
        return Err(invalid("extra matrix values"));
    }
    pipeline.close(entries.id, entries.kind, Some(root), 1, "entries")?;
    pipeline.push(root, 0, string(spec, "columns", &columns.to_string()))?;
    pipeline.push(
        root,
        2,
        string_array(spec, "header", header.iter().map(String::as_str)),
    )?;
    pipeline.push(root, 3, string(spec, "rows", &rows.to_string()))?;
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

struct Tokens<R> {
    reader: R,
    pending: VecDeque<String>,
}

impl<R: BufRead> Tokens<R> {
    fn next(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        loop {
            if let Some(token) = self.pending.pop_front() {
                return Ok(Some(token));
            }
            line.clear();
            if self.reader.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if !line.trim_start().starts_with('%') {
                self.pending
                    .extend(line.split_whitespace().map(str::to_owned));
            }
        }
    }
}
