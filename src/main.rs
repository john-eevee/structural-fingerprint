//! Command-line access to structural and byte fingerprints.

use clap::{Args, Parser, Subcommand};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{
    ChangeKind, Format, Manifest, Mode, hex_digest, raw_digest,
};

#[derive(Parser)]
#[command(version, about = "Fingerprint and compare research artifacts")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the structural BLAKE3 digest as lowercase hex.
    Digest(Input),
    /// Print the exact-byte BLAKE3 digest, including any compression envelope.
    Raw {
        /// Input file or - for standard input.
        path: PathBuf,
    },
    /// Write a JSON Merkle manifest to standard output.
    Manifest(Input),
    /// Compare two JSON manifests. Exit 1 for differences, 0 for equality.
    Compare {
        /// Baseline manifest.
        before: PathBuf,
        /// Candidate manifest.
        after: PathBuf,
    },
}

#[derive(Args)]
struct Input {
    /// Artifact format.
    #[arg(short, long, value_enum)]
    format: Format,
    /// Equivalence policy. Non-structural modes require FASTA or FASTQ.
    #[arg(short, long, value_enum, default_value = "structural")]
    mode: Mode,
    /// External FASTA reference for CRAM input.
    #[arg(long)]
    reference_fasta: Option<PathBuf>,
    /// Input file or - for standard input.
    path: PathBuf,
}

impl Input {
    fn document(self) -> io::Result<Document> {
        let mut doc = if self.path == std::path::Path::new("-") {
            Document::from_reader(self.format, io::stdin().lock())
        } else {
            Document::from_path(self.format, self.path)
        };
        if let Some(path) = self.reference_fasta {
            if self.format != Format::Cram {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--reference-fasta requires --format cram",
                ));
            }
            doc = doc.with_reference_fasta(fs::read(path)?);
        }
        Ok(doc.with_mode(self.mode))
    }
}

fn run(command: Command, mut output: impl Write) -> io::Result<ExitCode> {
    let mut status = ExitCode::SUCCESS;
    match command {
        Command::Raw { path } => {
            let digest = if path == std::path::Path::new("-") {
                raw_digest(io::stdin().lock())?
            } else {
                raw_digest(File::open(path)?)?
            };
            write!(output, "{}", hex_digest(&digest))?;
        }
        Command::Digest(input) => {
            let digest = input.document()?.structural_digest()?;
            write!(output, "{}", hex_digest(&digest))?;
        }
        Command::Manifest(input) => input.document()?.structural_indexed()?.write(&mut output)?,
        Command::Compare { before, after } => {
            let before = Manifest::read(BufReader::new(File::open(before)?))?;
            let after = Manifest::read(BufReader::new(File::open(after)?))?;
            let mut changes = before.compare(&after)?;
            changes.retain(|change| change.kind != ChangeKind::Unchanged || change.reordered);
            if !changes.is_empty() {
                status = ExitCode::FAILURE;
            }
            serde_json::to_writer(&mut output, &changes)?;
        }
    }
    writeln!(output)?;
    output.flush()?;
    Ok(status)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command, BufWriter::new(io::stdout().lock())) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("structural-fingerprint: {error}");
            ExitCode::from(2)
        }
    }
}
