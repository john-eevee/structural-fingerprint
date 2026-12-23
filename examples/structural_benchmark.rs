//! Read FASTA, FASTQ or JSON input and measure structural fingerprint generation.

use std::{io, time::Instant};
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{DEFAULT_DISK_INDEX_THRESHOLD, Format, Mode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "usage: structural_benchmark fasta|fastq|json [path [index-threshold [fastq-workers|fasta-parallel-0-or-1]]]";
    let path = args.get(1);
    let threshold = args
        .get(2)
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(DEFAULT_DISK_INDEX_THRESHOLD);
    let workers = args.get(3).map(|value| value.parse()).transpose()?;
    let started = Instant::now();
    let format = match args.first().map(String::as_str) {
        Some("fasta") => Format::Fasta,
        Some("fastq") => Format::Fastq,
        Some("json") => Format::Json,
        _ => return Err(usage.into()),
    };
    let mut input = path
        .map_or_else(
            || Document::from_reader(format, io::BufReader::new(io::stdin())),
            |path| Document::from_path(format, path),
        )
        .with_disk_index_threshold(threshold);
    if matches!(format, Format::Fasta | Format::Fastq) {
        input = input.with_mode(Mode::OrderIndependent);
    }
    if format == Format::Fasta {
        if workers.is_some_and(|value| value > 1) {
            return Err(
                "FASTA parallel flag must be 0 or 1; set RAYON_NUM_THREADS to choose thread count"
                    .into(),
            );
        }
        input = input.with_parallel_hashing(workers == Some(1));
    } else if let Some(workers) = workers {
        input = input.with_workers(workers);
    }
    let indexed = input.structural_indexed()?;
    println!(
        "{}-byte digest, disk index: {}, in {:?}",
        indexed.root_digest().len(),
        indexed.is_disk_backed(),
        started.elapsed()
    );
    println!("root: {:?}", indexed.root_digest());
    Ok(())
}
