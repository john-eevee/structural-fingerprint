use super::{
    invalid,
    nodes::{boolean, object, open, string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    files::copy_cancellable,
    index_pipeline::Pipeline,
    structural::{Kind, Node, Specification},
    structural_index::{Index, Parent},
};
use hdf5_reader::{
    Attribute, Dataset, Datatype, H5Type, SliceInfo, SliceInfoElem, StringPadding, StringSize,
    VarLenKind, group::Group,
};
use netcdf_reader::{NcFile, NcFormat, NcGroup, NcSliceInfo, NcSliceInfoElem, NcType};
use std::{
    io::{self, Read},
    path::Path,
};

const SLAB_BYTES: usize = 256 * 1024;
const HASH_CHUNK: usize = 4096;

fn temporary(
    mut input: impl Read,
    token: Option<&CancellationToken>,
) -> io::Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new()?;
    copy_cancellable(&mut input, &mut file, token)?;
    Ok(file)
}

fn shape_node(spec: Specification, identity: &str, shape: &[u64]) -> Node {
    let dims = shape.iter().map(u64::to_string).collect::<Vec<_>>();
    string_array(spec, identity, dims.iter().map(String::as_str))
}

fn attributes(
    spec: Specification,
    values: Vec<Attribute>,
    token: Option<&CancellationToken>,
) -> io::Result<Node> {
    let mut result = Vec::new();
    for value in values {
        cancel::check(token)?;
        let content = if let Some(strings) = value.decoded_strings {
            string_array(spec, "strings", strings.iter().map(String::as_str))
        } else {
            if matches!(
                value.datatype,
                Datatype::VarLen { .. } | Datatype::Reference { .. }
            ) {
                return Err(invalid("unsupported HDF5 attribute datatype"));
            }
            string(
                spec,
                "bytes_blake3",
                blake3::hash(&value.raw_data).to_hex().as_str(),
            )
        };
        result.push(object(
            spec,
            value.name,
            vec![
                string(spec, "datatype", &format!("{:?}", value.datatype)),
                shape_node(spec, "shape", &value.shape),
                object(spec, "content", vec![content]),
            ],
        ));
    }
    Ok(object(spec, "attributes", result))
}

// Each selection is contiguous in logical row-major order. Choose a full
// suffix of dimensions and split the preceding dimension into bounded slabs.
struct Slabs<'a> {
    shape: &'a [u64],
    start: Vec<u64>,
    split: usize,
    width: u64,
    done: bool,
}

impl<'a> Slabs<'a> {
    fn new(shape: &'a [u64], max_elements: usize) -> Self {
        let limit = max_elements.max(1) as u64;
        let mut suffix = 1;
        let mut split = shape.len().saturating_sub(1);
        for (index, &size) in shape.iter().enumerate().rev() {
            split = index;
            if size > limit / suffix || index == 0 {
                break;
            }
            suffix *= size.max(1);
        }
        Self {
            shape,
            start: vec![0; shape.len()],
            split,
            width: limit / suffix,
            done: shape.contains(&0),
        }
    }
}

impl Iterator for Slabs<'_> {
    type Item = Vec<(u64, u64)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if self.shape.is_empty() {
            self.done = true;
            return Some(Vec::new());
        }
        let selection = self
            .shape
            .iter()
            .enumerate()
            .map(|(index, &size)| match index.cmp(&self.split) {
                std::cmp::Ordering::Less => (self.start[index], self.start[index] + 1),
                std::cmp::Ordering::Equal => (
                    self.start[index],
                    self.start[index].saturating_add(self.width).min(size),
                ),
                std::cmp::Ordering::Greater => (0, size),
            })
            .collect::<Vec<_>>();
        self.start[self.split] = selection[self.split].1;
        for index in (0..=self.split).rev() {
            if self.start[index] < self.shape[index] {
                break;
            }
            self.start[index] = 0;
            if index == 0 {
                self.done = true;
                break;
            }
            self.start[index - 1] += 1;
        }
        Some(selection)
    }
}

// The HDF5 reader's public custom-type API exposes each element in its
// original datatype byte order, including compound and opaque elements.
#[derive(Clone)]
struct RawElement(Vec<u8>);
impl H5Type for RawElement {
    fn hdf5_type() -> Datatype {
        <u8 as H5Type>::hdf5_type()
    }
    fn from_bytes(bytes: &[u8], _dtype: &Datatype) -> hdf5_reader::error::Result<Self> {
        Ok(Self(bytes.to_vec()))
    }
    fn element_size(dtype: &Datatype) -> usize {
        hdf5_reader::dtype_element_size(dtype).unwrap_or(0)
    }
}

fn each_raw(
    dataset: &Dataset,
    mut visit: impl FnMut(&[u8]) -> io::Result<()>,
    token: Option<&CancellationToken>,
) -> io::Result<()> {
    if dataset.num_elements().map_err(invalid)? == 0 {
        return Ok(());
    }
    let element_size = dataset.raw_element_size().map_err(invalid)?;
    for selection in Slabs::new(dataset.shape(), SLAB_BYTES / element_size.max(1)) {
        cancel::check(token)?;
        let selection = SliceInfo {
            selections: selection
                .into_iter()
                .map(|(start, end)| SliceInfoElem::Slice {
                    start,
                    end,
                    step: 1,
                })
                .collect(),
        };
        let values = dataset
            .read_slice::<RawElement>(&selection)
            .map_err(invalid)?;
        for (index, value) in values.iter().enumerate() {
            if index % 1024 == 0 {
                cancel::check(token)?;
            }
            visit(&value.0)?;
        }
    }
    Ok(())
}

fn strings(
    dataset: &Dataset,
    mut visit: impl FnMut(&str) -> io::Result<()>,
    token: Option<&CancellationToken>,
) -> io::Result<()> {
    let (variable, padding) = match dataset.dtype() {
        Datatype::String { size, padding, .. } => (matches!(size, StringSize::Variable), *padding),
        Datatype::VarLen {
            kind: VarLenKind::String,
            base,
            padding,
            ..
        } if base.is_vlen_string_base() => (true, *padding),
        _ => return Err(invalid("unsupported HDF5 string datatype")),
    };
    each_raw(
        dataset,
        |raw| {
            cancel::check(token)?;
            let decoded;
            let bytes = if variable {
                decoded = dataset
                    .resolve_vlen_reference_bytes(raw, 1)
                    .map_err(invalid)?;
                &decoded
            } else {
                raw
            };
            let end = match padding {
                StringPadding::NullTerminate => bytes
                    .iter()
                    .position(|&byte| byte == 0)
                    .unwrap_or(bytes.len()),
                StringPadding::NullPad => bytes
                    .iter()
                    .rposition(|&byte| byte != 0)
                    .map_or(0, |index| index + 1),
                StringPadding::SpacePad => bytes
                    .iter()
                    .rposition(|&byte| byte != b' ')
                    .map_or(0, |index| index + 1),
            };
            visit(std::str::from_utf8(&bytes[..end]).map_err(invalid)?)
        },
        token,
    )
}

struct Chunks<'a> {
    pipeline: &'a mut Pipeline,
    spec: Specification,
    parent: Parent,
    ordinal: usize,
    buffer: Vec<u8>,
}
impl Chunks<'_> {
    fn push(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let count = bytes.len().min(HASH_CHUNK - self.buffer.len());
            self.buffer.extend_from_slice(&bytes[..count]);
            bytes = &bytes[count..];
            if self.buffer.len() == HASH_CHUNK {
                self.flush()?;
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> io::Result<()> {
        if !self.buffer.is_empty() {
            self.pipeline.push(
                self.parent,
                self.ordinal,
                string(
                    self.spec,
                    self.ordinal.to_string(),
                    blake3::hash(&self.buffer).to_hex().as_str(),
                ),
            )?;
            self.ordinal += 1;
            self.buffer.clear();
        }
        Ok(())
    }
}

fn chunk_content(
    pipeline: &mut Pipeline,
    spec: Specification,
    content: Parent,
    read: impl FnOnce(&mut Chunks<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let parent = open(pipeline, Some(content), 0, "chunks_blake3", Kind::Array)?;
    let mut chunks = Chunks {
        pipeline,
        spec,
        parent,
        ordinal: 0,
        buffer: Vec::with_capacity(HASH_CHUNK),
    };
    read(&mut chunks)?;
    chunks.flush()?;
    pipeline.close(parent.id, parent.kind, Some(content), 0, "chunks_blake3")
}

fn string_content(
    pipeline: &mut Pipeline,
    spec: Specification,
    content: Parent,
    dataset: &Dataset,
    token: Option<&CancellationToken>,
) -> io::Result<()> {
    let parent = open(pipeline, Some(content), 0, "strings", Kind::Array)?;
    let mut ordinal = 0;
    strings(
        dataset,
        |value| {
            pipeline.push(parent, ordinal, string(spec, ordinal.to_string(), value))?;
            ordinal += 1;
            Ok(())
        },
        token,
    )?;
    pipeline.close(parent.id, parent.kind, Some(content), 0, "strings")
}

pub(super) fn hdf5(
    input: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let file = temporary(input, token)?;
    cancel::check(token)?;
    let hdf5 = hdf5_reader::Hdf5File::open_with_options(
        file.path(),
        hdf5_reader::OpenOptions::default().with_chunk_cache_bytes(0),
    )
    .map_err(invalid)?;
    cancel::check(token)?;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    hdf_group(
        &mut pipeline,
        spec,
        None,
        0,
        "",
        &hdf5.root_group().map_err(invalid)?,
        0,
        token,
    )?;
    pipeline.finish()
}

#[allow(clippy::too_many_arguments)] // Native dataset traversal with explicit parent, path and cancellation.
fn hdf_group(
    pipeline: &mut Pipeline,
    spec: Specification,
    parent: Option<Parent>,
    ordinal: usize,
    identity: &str,
    value: &Group,
    depth: usize,
    token: Option<&CancellationToken>,
) -> io::Result<()> {
    cancel::check(token)?;
    if depth > 128 {
        return Err(invalid("HDF5 group nesting limit exceeded"));
    }
    let root = open(pipeline, parent, ordinal, identity, Kind::Object)?;
    pipeline.push(
        root,
        0,
        attributes(spec, value.attributes().map_err(invalid)?, token)?,
    )?;
    let datasets = open(pipeline, Some(root), 1, "datasets", Kind::Object)?;
    for (index, dataset) in value.datasets().map_err(invalid)?.iter().enumerate() {
        cancel::check(token)?;
        let name = dataset.name();
        let node = open(pipeline, Some(datasets), index, name, Kind::Object)?;
        pipeline.push(node, 0, attributes(spec, dataset.attributes(), token)?)?;
        let content = open(pipeline, Some(node), 1, "content", Kind::Object)?;
        match dataset.dtype() {
            Datatype::String { .. }
            | Datatype::VarLen {
                kind: VarLenKind::String,
                ..
            } => string_content(pipeline, spec, content, dataset, token)?,
            Datatype::VarLen { .. } | Datatype::Reference { .. } => {
                return Err(invalid("unsupported HDF5 dataset datatype"));
            }
            _ => chunk_content(pipeline, spec, content, |chunks| {
                each_raw(dataset, |bytes| chunks.push(bytes), token)
            })?,
        }
        pipeline.close(content.id, content.kind, Some(node), 1, "content")?;
        pipeline.push(
            node,
            2,
            string(spec, "datatype", &format!("{:?}", dataset.dtype())),
        )?;
        pipeline.push(node, 3, shape_node(spec, "shape", dataset.shape()))?;
        pipeline.close(node.id, node.kind, Some(datasets), index, name)?;
    }
    pipeline.close(datasets.id, datasets.kind, Some(root), 1, "datasets")?;
    let groups = open(pipeline, Some(root), 2, "groups", Kind::Object)?;
    for (index, child) in value.groups().map_err(invalid)?.iter().enumerate() {
        cancel::check(token)?;
        hdf_group(
            pipeline,
            spec,
            Some(groups),
            index,
            child.name(),
            child,
            depth + 1,
            token,
        )?;
    }
    pipeline.close(groups.id, groups.kind, Some(root), 2, "groups")?;
    pipeline.close(root.id, root.kind, parent, ordinal, identity)
}

pub(super) fn netcdf(
    input: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let temporary = temporary(input, token)?;
    cancel::check(token)?;
    let file = NcFile::open(temporary.path()).map_err(invalid)?;
    cancel::check(token)?;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let source = NcSource {
        file: &file,
        path: temporary.path(),
        spec,
        token: token.cloned(),
    };
    source.group(
        &mut pipeline,
        None,
        0,
        "",
        "",
        file.root_group().map_err(invalid)?,
        0,
    )?;
    pipeline.finish()
}

struct NcSource<'a> {
    file: &'a NcFile,
    path: &'a Path,
    spec: Specification,
    token: Option<CancellationToken>,
}
impl NcSource<'_> {
    fn attrs(&self, values: &[netcdf_reader::NcAttribute]) -> Node {
        object(
            self.spec,
            "attributes",
            values
                .iter()
                .map(|attr| string(self.spec, &attr.name, &format!("{:?}", attr.value)))
                .collect(),
        )
    }
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Native dataset traversal with explicit parent and path.
    fn group(
        &self,
        pipeline: &mut Pipeline,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        path: &str,
        value: &NcGroup,
        depth: usize,
    ) -> io::Result<()> {
        cancel::check(self.token.as_ref())?;
        if depth > 128 {
            return Err(invalid("NetCDF group nesting limit exceeded"));
        }
        let spec = self.spec;
        let root = open(pipeline, parent, ordinal, identity, Kind::Object)?;
        pipeline.push(root, 0, self.attrs(&value.attributes))?;
        pipeline.push(
            root,
            1,
            object(
                spec,
                "dimensions",
                value
                    .dimensions
                    .iter()
                    .map(|dim| {
                        object(
                            spec,
                            &dim.name,
                            vec![
                                string(spec, "size", &dim.size.to_string()),
                                boolean(spec, "unlimited", dim.is_unlimited),
                            ],
                        )
                    })
                    .collect(),
            ),
        )?;
        let variables = open(pipeline, Some(root), 3, "variables", Kind::Object)?;
        for (index, variable) in value.variables.iter().enumerate() {
            cancel::check(self.token.as_ref())?;
            let name = format!("{path}/{}", variable.name);
            let node = open(
                pipeline,
                Some(variables),
                index,
                &variable.name,
                Kind::Object,
            )?;
            pipeline.push(node, 0, self.attrs(&variable.attributes))?;
            let content = open(pipeline, Some(node), 1, "content", Kind::Object)?;
            let shape = variable.shape();
            macro_rules! numeric {
                ($ty:ty) => {
                    chunk_content(pipeline, spec, content, |chunks| {
                        for selection in Slabs::new(&shape, SLAB_BYTES / std::mem::size_of::<$ty>())
                        {
                            cancel::check(self.token.as_ref())?;
                            let selection = NcSliceInfo {
                                selections: selection
                                    .into_iter()
                                    .map(|(start, end)| NcSliceInfoElem::Slice {
                                        start,
                                        end,
                                        step: 1,
                                    })
                                    .collect(),
                            };
                            let values = self
                                .file
                                .read_variable_slice::<$ty>(&name, &selection)
                                .map_err(invalid)?;
                            for value in &values {
                                chunks.push(&value.to_be_bytes())?;
                            }
                        }
                        Ok(())
                    })?
                };
            }
            match variable.dtype {
                NcType::Byte => numeric!(i8),
                NcType::Short => numeric!(i16),
                NcType::Int => numeric!(i32),
                NcType::Float => numeric!(f32),
                NcType::Double => numeric!(f64),
                NcType::UByte => numeric!(u8),
                NcType::UShort => numeric!(u16),
                NcType::UInt => numeric!(u32),
                NcType::Int64 => numeric!(i64),
                NcType::UInt64 => numeric!(u64),
                NcType::Char => {
                    // The existing policy accepts only one string in a char variable.
                    let count = shape[..shape.len().saturating_sub(1)]
                        .iter()
                        .try_fold(1u64, |product, &size| product.checked_mul(size))
                        .ok_or_else(|| invalid("NetCDF char shape overflow"))?;
                    if count != 1 {
                        return Err(invalid("NetCDF char variable must contain one string"));
                    }
                    let mut bytes = Vec::new();
                    if matches!(self.file.format(), NcFormat::Nc4 | NcFormat::Nc4Classic) {
                        let hdf5 = hdf5_reader::Hdf5File::open(self.path).map_err(invalid)?;
                        let dataset = hdf5
                            .dataset(&name)
                            .map_err(invalid)?
                            .with_padded_shape(&shape)
                            .map_err(invalid)?;
                        each_raw(
                            &dataset,
                            |value| {
                                bytes.extend_from_slice(value);
                                Ok(())
                            },
                            self.token.as_ref(),
                        )?;
                    } else {
                        for selection in Slabs::new(&shape, SLAB_BYTES) {
                            cancel::check(self.token.as_ref())?;
                            let selection = NcSliceInfo {
                                selections: selection
                                    .into_iter()
                                    .map(|(start, end)| NcSliceInfoElem::Slice {
                                        start,
                                        end,
                                        step: 1,
                                    })
                                    .collect(),
                            };
                            bytes.extend(
                                self.file
                                    .read_variable_slice::<u8>(&name, &selection)
                                    .map_err(invalid)?
                                    .iter()
                                    .copied(),
                            );
                        }
                    }
                    let text = String::from_utf8_lossy(&bytes);
                    pipeline.push(
                        content,
                        0,
                        string(spec, "text", text.trim_end_matches('\0')),
                    )?;
                }
                NcType::String => {
                    let hdf5 = hdf5_reader::Hdf5File::open(self.path).map_err(invalid)?;
                    let dataset = hdf5
                        .dataset(&name)
                        .map_err(invalid)?
                        .with_padded_shape(&shape)
                        .map_err(invalid)?;
                    string_content(pipeline, spec, content, &dataset, self.token.as_ref())?;
                }
                _ => return Err(invalid("unsupported NetCDF user-defined datatype")),
            }
            pipeline.close(content.id, content.kind, Some(node), 1, "content")?;
            pipeline.push(
                node,
                2,
                string(spec, "datatype", &format!("{:?}", variable.dtype)),
            )?;
            pipeline.push(
                node,
                3,
                string_array(
                    spec,
                    "dimensions",
                    variable.dimensions.iter().map(|dim| dim.name.as_str()),
                ),
            )?;
            pipeline.push(node, 4, shape_node(spec, "shape", &shape))?;
            pipeline.close(node.id, node.kind, Some(variables), index, &variable.name)?;
        }
        pipeline.close(variables.id, variables.kind, Some(root), 3, "variables")?;
        let groups = open(pipeline, Some(root), 2, "groups", Kind::Object)?;
        for (index, child) in value.groups.iter().enumerate() {
            cancel::check(self.token.as_ref())?;
            self.group(
                pipeline,
                Some(groups),
                index,
                &child.name,
                &format!("{path}/{}", child.name),
                child,
                depth + 1,
            )?;
        }
        pipeline.close(groups.id, groups.kind, Some(root), 2, "groups")?;
        pipeline.close(root.id, root.kind, parent, ordinal, identity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        formats::Document,
        structural::{Format, Mode, leaf},
    };

    fn child<'a>(node: &'a Node, identity: &str) -> &'a Node {
        node.children
            .iter()
            .find(|node| node.identity == identity)
            .unwrap()
    }

    #[test]
    fn scientific_hyperslabs_match_complete_logical_payload() {
        for (format, input) in [
            (
                Format::Hdf5,
                include_bytes!("../../tests/data/formats/slabs.h5").as_slice(),
            ),
            (
                Format::Netcdf,
                include_bytes!("../../tests/data/formats/slabs.nc").as_slice(),
            ),
        ] {
            let spec = Specification::new(format, Mode::Structural);
            let manifest = Document::from_bytes(format, input).structural().unwrap();
            let datasets = child(
                &manifest.root,
                if format == Format::Hdf5 {
                    "datasets"
                } else {
                    "variables"
                },
            );
            let values = child(child(child(datasets, "values"), "content"), "chunks_blake3");
            let bytes: Vec<_> = (0i32..140_000)
                .flat_map(|value| {
                    if format == Format::Hdf5 {
                        (value % 7).to_le_bytes()
                    } else {
                        (value % 7).to_be_bytes()
                    }
                })
                .collect();
            let expected: Vec<_> = bytes
                .chunks(HASH_CHUNK)
                .map(|chunk| {
                    leaf(
                        spec,
                        Kind::String,
                        &[blake3::hash(chunk).to_hex().as_bytes()],
                    )
                    .digest
                })
                .collect();
            assert_eq!(
                values
                    .children
                    .iter()
                    .map(|node| &node.digest)
                    .collect::<Vec<_>>(),
                expected.iter().collect::<Vec<_>>(),
                "{format:?}"
            );
            let strings = child(child(child(datasets, "strings"), "content"), "strings");
            let expected = ["alpha", "β", ""]
                .map(|value| leaf(spec, Kind::String, &[value.as_bytes()]).digest);
            assert_eq!(
                strings
                    .children
                    .iter()
                    .map(|node| &node.digest)
                    .collect::<Vec<_>>(),
                expected.iter().collect::<Vec<_>>(),
                "{format:?}"
            );
        }
    }
}
