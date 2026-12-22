use super::invalid;
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Node, Specification, container, leaf};
use crate::structural_index::{Index, Parent};
use std::io::{self, Read};

pub(super) fn table(
    input: impl Read,
    delimiter: u8,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
) -> io::Result<Index> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .from_reader(input);
    let mut pipeline = Pipeline::new(spec, threshold, workers);
    let root = pipeline.open(
        None,
        0,
        Node {
            identity: String::new(),
            kind: Kind::Array,
            digest: Vec::new(),
            children: Vec::new(),
        },
    )?;
    let parent = Parent {
        id: root,
        kind: Kind::Array,
    };
    for (ordinal, record) in reader.records().enumerate() {
        let record = record.map_err(invalid)?;
        let cells = record
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let mut node = leaf(spec, Kind::String, &[cell.as_bytes()]);
                node.identity = index.to_string();
                node
            })
            .collect();
        let mut row = container(spec, Kind::Array, cells);
        row.identity = ordinal.to_string();
        pipeline.push(parent, ordinal, row)?;
    }
    pipeline.close(root, Kind::Array, None, 0, "")?;
    pipeline.finish()
}
