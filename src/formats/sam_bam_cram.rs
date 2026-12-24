use super::{invalid, record_sink::RecordSink};
use crate::cancel::{self, CancellationToken};
use crate::structural::{Format, Specification};
use crate::structural_index::Index;
use std::io;

pub(super) fn alignments(
    reader: impl io::BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    reference: Option<&[u8]>,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    use noodles_sam::alignment::io::Write as _;
    let sink = RecordSink::new(spec, threshold, workers, b'@', token)?;
    let mut writer = noodles_sam::io::Writer::new(sink);
    match spec.format {
        Format::Sam => {
            let mut reader = noodles_sam::io::Reader::new(reader);
            let header = reader.read_header()?;
            writer.write_alignment_header(&header)?;
            for record in reader.records() {
                writer.write_alignment_record(&header, &record?)?;
            }
        }
        Format::Bam => {
            let mut reader = noodles_bam::io::Reader::from(reader);
            let header = reader.read_header()?;
            writer.write_alignment_header(&header)?;
            for record in reader.records() {
                writer.write_alignment_record(&header, &record?)?;
            }
        }
        Format::Cram => {
            let mut builder = noodles_cram::io::reader::Builder::default();
            if let Some(reference) = reference {
                let mut fasta = noodles_fasta::io::Reader::new(io::Cursor::new(reference));
                let mut loaded = Vec::new();
                for record in fasta.records() {
                    cancel::check(token)?;
                    loaded.push(record?);
                }
                let repository = noodles_fasta::Repository::new(
                    noodles_fasta::repository::adapters::Records::from(loaded),
                );
                builder = builder.set_reference_sequence_repository(repository);
            }
            let mut reader = builder.build_from_reader(reader);
            let header = reader.read_header()?;
            writer.write_alignment_header(&header)?;
            for record in reader.records(&header) {
                writer.write_alignment_record(&header, &record?)?;
            }
        }
        _ => return Err(invalid("unsupported alignment format")),
    }
    writer.into_inner().finish()
}
