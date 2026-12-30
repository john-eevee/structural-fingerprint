use super::{
    invalid,
    nodes::{open, optional_string, string},
    npy::numpy_array,
};
use crate::cancel::{self, CancellationToken};
use crate::files::copy_cancellable;
use crate::index_pipeline::Pipeline;
use crate::structural::{Format, Kind, Node, Specification, container};
use crate::structural_index::Index;
use std::io::{self, Read, Seek};

pub(super) fn tar(
    reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    let mut archive = tar::Archive::new(reader);
    for (ordinal, entry) in archive.entries()?.enumerate() {
        cancel::check(token)?;
        let entry = entry?;
        let name = entry
            .path()?
            .to_str()
            .ok_or_else(|| invalid("non-UTF-8 TAR path"))?
            .to_owned();
        let kind = entry.header().entry_type().as_byte().to_string();
        let target = entry
            .link_name()?
            .map(|path| path.to_string_lossy().into_owned());
        pipeline.push(
            root,
            ordinal,
            archive_member(spec, name, &kind, target.as_deref(), entry, token)?,
        )?;
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

// ZIP central directories require seeking. Spool decoded streams to a private
// temporary file so archive size does not determine heap usage.
#[allow(clippy::case_sensitive_file_extension_comparisons)] // NPZ requires names ending in .npy.
pub(super) fn zip(
    mut reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut file = tempfile::tempfile()?;
    copy_cancellable(&mut reader, &mut file, token)?;
    cancel::check(token)?;
    file.rewind()?;
    let mut archive = zip::ZipArchive::new(file).map_err(invalid)?;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    for ordinal in 0..archive.len() {
        cancel::check(token)?;
        let member = archive.by_index(ordinal).map_err(invalid)?;
        let name = member.name().map_err(invalid)?.into_owned();
        if spec.format == Format::Npz {
            if !name.ends_with(".npy") {
                return Err(invalid("NPZ requires unique .npy members"));
            }
            numpy_array(
                &mut pipeline,
                spec,
                Some(root),
                ordinal,
                &name,
                member,
                token,
            )?;
        } else {
            let kind = if member.is_dir() { "directory" } else { "file" };
            pipeline.push(
                root,
                ordinal,
                archive_member(spec, name, kind, None, member, token)?,
            )?;
        }
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

fn archive_member(
    spec: Specification,
    name: String,
    kind: &str,
    target: Option<&str>,
    mut content: impl Read,
    token: Option<&CancellationToken>,
) -> io::Result<Node> {
    let mut hash = blake3::Hasher::new();
    copy_cancellable(&mut content, &mut hash, token)?;
    let target = optional_string(spec, "target", target);
    let mut member = container(
        spec,
        Kind::Object,
        vec![
            string(spec, "content_blake3", hash.finalize().to_hex().as_str()),
            string(spec, "kind", kind),
            target,
        ],
    );
    member.identity = name;
    Ok(member)
}
