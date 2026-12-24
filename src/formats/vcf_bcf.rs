use super::record_sink::RecordSink;
use crate::cancel::CancellationToken;
use crate::structural::{Format, Specification};
use crate::structural_index::Index;
use std::io;

pub(super) fn variants(
    reader: impl io::BufRead,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    use noodles_vcf::variant::io::Write as _;
    let sink = RecordSink::new(spec, threshold, workers, b'#', token)?;
    let mut writer = noodles_vcf::io::Writer::new(sink);
    if spec.format == Format::Bcf {
        let mut reader = noodles_bcf::io::Reader::from(reader);
        let header = reader.read_header()?;
        writer.write_variant_header(&header)?;
        for record in reader.records() {
            writer.write_variant_record(&header, &record?)?;
        }
    } else {
        let mut reader = noodles_vcf::io::Reader::new(reader);
        let header = reader.read_header()?;
        writer.write_variant_header(&header)?;
        for record in reader.records() {
            writer.write_variant_record(&header, &record?)?;
        }
    }
    writer.into_inner().finish()
}
