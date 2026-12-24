use super::{
    invalid,
    nodes::{open, string},
};
use crate::cancel::{self, CancellationToken};
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Specification, container};
use crate::structural_index::{Index, Parent};
use std::io::{self, Read};

pub(super) fn numpy(
    reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    numpy_array(&mut pipeline, spec, None, 0, "", reader, token)?;
    pipeline.finish()
}

pub(super) fn numpy_array(
    pipeline: &mut Pipeline,
    spec: Specification,
    parent: Option<Parent>,
    ordinal: usize,
    identity: &str,
    reader: impl Read,
    token: Option<&CancellationToken>,
) -> io::Result<()> {
    cancel::check(token)?;
    let file = npyz::NpyFile::new(reader)?;
    if file.uses_pickled_array() {
        return Err(invalid("object arrays are unsupported"));
    }
    let dtype = file.dtype();
    let item_size = dtype
        .num_bytes()
        .ok_or_else(|| invalid("unsupported NumPy dtype"))?;
    let expected = file
        .len()
        .checked_mul(item_size as u64)
        .ok_or_else(|| invalid("NumPy array size overflow"))?;
    let root = open(pipeline, parent, ordinal, identity, Kind::Object)?;
    let chunks = open(pipeline, Some(root), 0, "data_chunks_blake3", Kind::Array)?;
    let shape: Vec<_> = file
        .shape()
        .iter()
        .enumerate()
        .map(|(index, length)| string(spec, index.to_string(), &length.to_string()))
        .collect();
    let order = format!("{:?}", file.order());
    let mut reader = file.into_inner();
    let mut buffer = [0; 4096];
    let mut remaining = expected;
    let mut chunk = 0;
    while remaining > 0 {
        cancel::check(token)?;
        let size = usize::try_from(remaining.min(buffer.len() as u64)).map_err(invalid)?;
        reader.read_exact(&mut buffer[..size])?;
        let digest = blake3::hash(&buffer[..size]).to_hex();
        pipeline.push(
            chunks,
            chunk,
            string(spec, chunk.to_string(), digest.as_str()),
        )?;
        chunk += 1;
        remaining -= size as u64;
    }
    if reader.read(&mut buffer[..1])? != 0 {
        return Err(invalid(
            "NumPy payload length does not match its shape and dtype",
        ));
    }
    pipeline.close(chunks.id, chunks.kind, Some(root), 0, "data_chunks_blake3")?;
    pipeline.push(root, 1, string(spec, "dtype", &dtype.descr()))?;
    pipeline.push(root, 2, string(spec, "order", &order))?;
    let mut shape = container(spec, Kind::Array, shape);
    shape.identity = "shape".into();
    pipeline.push(root, 3, shape)?;
    pipeline.close(root.id, root.kind, parent, ordinal, identity)
}
