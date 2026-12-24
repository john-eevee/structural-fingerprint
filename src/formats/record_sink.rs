use super::{
    invalid,
    nodes::{open, string, string_array},
};
use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Specification};
use crate::structural_index::{Index, Parent};
use std::io;

// The native SAM and VCF writers provide canonical textual field encodings.
// Consume each line as it is written, retaining only the current line.
pub(super) struct RecordSink {
    pipeline: Pipeline,
    spec: Specification,
    root: Parent,
    headers: Parent,
    records: Parent,
    header_prefix: u8,
    header_count: usize,
    record_count: usize,
    line: Vec<u8>,
    token: Option<CancellationToken>,
}

impl RecordSink {
    pub(super) fn new(
        spec: Specification,
        threshold: Option<usize>,
        workers: usize,
        header_prefix: u8,
        token: Option<&CancellationToken>,
    ) -> io::Result<Self> {
        let mut pipeline = Pipeline::new(spec, threshold, workers, token);
        let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
        let headers = open(&mut pipeline, Some(root), 0, "headers", Kind::Array)?;
        let records = open(&mut pipeline, Some(root), 1, "records", Kind::Array)?;
        Ok(Self {
            pipeline,
            spec,
            root,
            headers,
            records,
            header_prefix,
            header_count: 0,
            record_count: 0,
            line: Vec::new(),
            token: token.cloned(),
        })
    }

    fn line(&mut self) -> io::Result<()> {
        cancel::check(self.token.as_ref())?;
        let text = std::str::from_utf8(&self.line).map_err(invalid)?;
        let text = text.strip_suffix('\r').unwrap_or(text);
        if text.as_bytes().first() == Some(&self.header_prefix) {
            self.pipeline.push(
                self.headers,
                self.header_count,
                string(self.spec, self.header_count.to_string(), text),
            )?;
            self.header_count += 1;
        } else {
            let row = string_array(self.spec, self.record_count.to_string(), text.split('\t'));
            self.pipeline.push(self.records, self.record_count, row)?;
            self.record_count += 1;
        }
        self.line.clear();
        Ok(())
    }

    pub(super) fn finish(mut self) -> io::Result<Index> {
        cancel::check(self.token.as_ref())?;
        if !self.line.is_empty() {
            self.line()?;
        }
        self.pipeline.close(
            self.headers.id,
            self.headers.kind,
            Some(self.root),
            0,
            "headers",
        )?;
        self.pipeline.close(
            self.records.id,
            self.records.kind,
            Some(self.root),
            1,
            "records",
        )?;
        self.pipeline
            .close(self.root.id, self.root.kind, None, 0, "")?;
        self.pipeline.finish()
    }
}

impl io::Write for RecordSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        cancel::check(self.token.as_ref())?;
        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            if let Some(line) = part.strip_suffix(b"\n") {
                self.line.extend_from_slice(line);
                self.line()?;
            } else {
                self.line.extend_from_slice(part);
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
