//! Read a FASTA or JSON input and measure structural fingerprint generation.

use fingerprint::fasta::Fasta;
use fingerprint::json::Json;
use fingerprint::structural::{Aggregation, Mode};
use std::{io, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "usage: structural_benchmark fasta|json flat|merkle [path [json-index-threshold]]";
    let aggregation = match args.get(1).map(String::as_str) {
        Some("flat") => Aggregation::Flat,
        Some("merkle") => Aggregation::Merkle,
        _ => return Err(usage.into()),
    };
    let path = args.get(2);
    let started = Instant::now();
    match args.first().map(String::as_str) {
        Some("fasta") => {
            let input = path.map_or_else(
                || Fasta::from_reader(io::BufReader::new(io::stdin())),
                Fasta::from_path,
            );
            let manifest = input.structural(Mode::OrderIndependent, aggregation)?;
            println!(
                "{} records in {:?}",
                manifest.root.children.len(),
                started.elapsed()
            );
        }
        Some("json") => {
            let mut input = path.map_or_else(
                || Json::from_reader(io::BufReader::new(io::stdin())),
                Json::from_path,
            );
            if let Some(threshold) = args.get(3) {
                input = input.with_disk_index_threshold(threshold.parse()?);
            }
            let manifest = input.structural_indexed(aggregation)?;
            println!(
                "{}-byte digest, disk index: {}, in {:?}",
                manifest.root_digest().len(),
                manifest.is_disk_backed(),
                started.elapsed()
            );
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}
