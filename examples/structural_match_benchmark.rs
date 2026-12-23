//! Measure FASTA manifest generation and structural comparison separately.

use std::{error::Error, time::Instant};
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{ChangeKind, Format, Mode};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return Err("usage: structural_match_benchmark <old.fasta> <new.fasta> <threshold>".into());
    }
    let threshold = args[2].parse()?;
    let mut manifests = Vec::new();
    for path in &args[..2] {
        let start = Instant::now();
        let index = Document::from_path(Format::Fasta, path)
            .with_disk_index_threshold(threshold)
            .with_mode(Mode::Structural)
            .structural_indexed()?;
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
