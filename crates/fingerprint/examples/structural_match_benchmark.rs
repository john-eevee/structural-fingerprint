//! Measure FASTA manifest generation and structural comparison separately.
use fingerprint::fasta::Fasta;
use fingerprint::structural::{Aggregation, ChangeKind, Mode};
use std::{error::Error, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        return Err(
            "usage: structural_match_benchmark <old.fasta> <new.fasta> <flat|merkle> <threshold>"
                .into(),
        );
    }
    let aggregation = match args[2].as_str() {
        "flat" => Aggregation::Flat,
        "merkle" => Aggregation::Merkle,
        _ => return Err("expected flat or merkle".into()),
    };
    let threshold = args[3].parse()?;
    let mut manifests = Vec::new();
    for path in &args[..2] {
        let start = Instant::now();
        let index = Fasta::from_path(path)
            .with_disk_index_threshold(threshold)
            .structural_indexed(Mode::Structural, aggregation)?;
        let disk = index.is_disk_backed();
        let manifest = index.into_manifest()?;
        println!(
            "generation and materialization: {:?}, disk: {}, records: {}",
            start.elapsed(),
            disk,
            manifest.root.children.len()
        );
        manifests.push(manifest);
    }
    let start = Instant::now();
    let changes = manifests[0].compare(&manifests[1])?;
    let differences = changes
        .iter()
        .filter(|change| change.kind != ChangeKind::Unchanged || change.reordered)
        .count();
    println!(
        "validation and comparison: {:?}, changes: {differences}",
        start.elapsed()
    );
    Ok(())
}
