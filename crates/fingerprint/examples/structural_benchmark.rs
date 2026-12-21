//! Read FASTA, FASTQ or JSON input and measure structural fingerprint generation.

use fingerprint::fasta::Fasta;
use fingerprint::fastq::Fastq;
use fingerprint::json::Json;
use fingerprint::structural::{Aggregation, DEFAULT_DISK_INDEX_THRESHOLD, Mode};
use std::{io, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "usage: structural_benchmark fasta|fastq|json flat|merkle [path [index-threshold [fastq-workers|fasta-parallel-0-or-1]]]";
    let aggregation = match args.get(1).map(String::as_str) {
        Some("flat") => Aggregation::Flat,
        Some("merkle") => Aggregation::Merkle,
        _ => return Err(usage.into()),
    };
    let path = args.get(2);
    let threshold = args
        .get(3)
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(DEFAULT_DISK_INDEX_THRESHOLD);
    let workers = args.get(4).map(|value| value.parse()).transpose()?;
    let started = Instant::now();
    let indexed = match args.first().map(String::as_str) {
        Some("fasta") => {
            if workers.is_some_and(|value| value > 1) {
                return Err("FASTA parallel flag must be 0 or 1; set RAYON_NUM_THREADS to choose thread count".into());
            }
            let input = path.map_or_else(
                || Fasta::from_reader(io::BufReader::new(io::stdin())),
                Fasta::from_path,
            );
            input
                .with_disk_index_threshold(threshold)
                .with_parallel_hashing(workers == Some(1))
                .structural_indexed(Mode::OrderIndependent, aggregation)?
        }
        Some("fastq") => {
            let mut input = path.map_or_else(
                || Fastq::from_reader(io::BufReader::new(io::stdin())),
                Fastq::from_path,
            );
            if let Some(workers) = workers {
                input = input.with_workers(workers);
            }
            input
                .with_disk_index_threshold(threshold)
                .structural_indexed(Mode::OrderIndependent, aggregation)?
        }
        Some("json") => {
            let input = path.map_or_else(
                || Json::from_reader(io::BufReader::new(io::stdin())),
                Json::from_path,
            );
            input
                .with_disk_index_threshold(threshold)
                .structural_indexed(aggregation)?
        }
        _ => return Err(usage.into()),
    };
    println!(
        "{}-byte digest, disk index: {}, in {:?}",
        indexed.root_digest().len(),
        indexed.is_disk_backed(),
        started.elapsed()
    );
    println!("root: {:?}", indexed.root_digest());
    Ok(())
}
