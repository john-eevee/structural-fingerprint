//! Shared helpers for building structural nodes.
use crate::index_pipeline::Pipeline;
use crate::structural::{Kind, Node, Specification, container, leaf};
use crate::structural_index::Parent;
use std::io;

pub(super) fn string(spec: Specification, identity: impl Into<String>, value: &str) -> Node {
    let mut node = leaf(spec, Kind::String, &[value.as_bytes()]);
    node.identity = identity.into();
    node
}

pub(super) fn open(
    pipeline: &mut Pipeline,
    parent: Option<Parent>,
    ordinal: usize,
    identity: &str,
    kind: Kind,
) -> io::Result<Parent> {
    let id = pipeline.open(
        parent,
        ordinal,
        Node {
            identity: identity.into(),
            kind,
            digest: Vec::new(),
            children: Vec::new(),
        },
    )?;
    Ok(Parent { id, kind })
}

pub(super) fn string_array<'a>(
    spec: Specification,
    identity: impl Into<String>,
    values: impl IntoIterator<Item = &'a str>,
) -> Node {
    let children = values
        .into_iter()
        .enumerate()
        .map(|(ordinal, value)| string(spec, ordinal.to_string(), value))
        .collect();
    let mut node = container(spec, Kind::Array, children);
    node.identity = identity.into();
    node
}

pub(super) fn object(
    spec: Specification,
    identity: impl Into<String>,
    mut children: Vec<Node>,
) -> Node {
    children.sort_unstable_by(|a, b| a.identity.cmp(&b.identity));
    let mut node = container(spec, Kind::Object, children);
    node.identity = identity.into();
    node
}

pub(super) fn array(
    spec: Specification,
    identity: impl Into<String>,
    mut children: Vec<Node>,
) -> Node {
    for (index, child) in children.iter_mut().enumerate() {
        child.identity = index.to_string();
    }
    let mut node = container(spec, Kind::Array, children);
    node.identity = identity.into();
    node
}

pub(super) fn optional_string(spec: Specification, identity: &str, value: Option<&str>) -> Node {
    value.map_or_else(
        || null(spec, identity),
        |value| string(spec, identity, value),
    )
}

pub(super) fn null(spec: Specification, identity: &str) -> Node {
    let mut node = leaf(spec, Kind::Null, &[]);
    node.identity = identity.into();
    node
}

pub(super) fn boolean(spec: Specification, identity: &str, value: bool) -> Node {
    let mut node = leaf(spec, Kind::Boolean, &[&[u8::from(value)]]);
    node.identity = identity.into();
    node
}
