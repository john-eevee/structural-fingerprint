//! Shared bounded structural hashing and indexing pipeline.

use crate::structural::{Node, Specification};
use crate::structural_index::{Id, Index, Parent, PreparedTree};
use rayon::prelude::*;
use std::io;

const RECORDS_PER_BATCH: usize = 256;
const BYTES_PER_BATCH: usize = 1024 * 1024;

struct Pending {
    ordinal: usize,
    node: Node,
}

/// Format parsers stream raw content into hashes, then submit completed nodes
/// or open and close containers here. Pending siblings are hashed in bounded
/// batches and written in source order, regardless of worker completion order.
pub(crate) struct Pipeline {
    index: Index,
    spec: Specification,
    workers: usize,
    pool: Option<rayon::ThreadPool>,
    parent: Option<Parent>,
    pending: Vec<Pending>,
    bytes: usize,
}

impl Pipeline {
    pub(crate) fn new(spec: Specification, threshold: Option<usize>, workers: usize) -> Self {
        Self {
            index: Index::new(spec, threshold),
            spec,
            workers,
            pool: None,
            parent: None,
            pending: Vec::new(),
            bytes: 0,
        }
    }

    pub(crate) fn open(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        node: Node,
    ) -> io::Result<Id> {
        self.flush()?;
        self.index.insert(parent, ordinal, node)
    }

    pub(crate) fn push(&mut self, parent: Parent, ordinal: usize, node: Node) -> io::Result<()> {
        if self.parent.is_some_and(|previous| previous.id != parent.id) {
            self.flush()?;
        }
        self.parent = Some(parent);
        self.bytes = self.bytes.saturating_add(node_size(&node));
        self.pending.push(Pending { ordinal, node });
        if self.pending.len() >= RECORDS_PER_BATCH || self.bytes >= BYTES_PER_BATCH {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some(parent) = self.parent.take() else {
            return Ok(());
        };
        let pending = std::mem::take(&mut self.pending);
        self.bytes = 0;
        let spec = self.spec;
        let prepare = |item: Pending| PreparedTree::new(spec, parent.kind, item.ordinal, item.node);
        let trees: Vec<_> = if self.workers > 1 {
            let pool = match &self.pool {
                Some(pool) => pool,
                None => self.pool.insert(
                    rayon::ThreadPoolBuilder::new()
                        .num_threads(self.workers)
                        .build()
                        .map_err(io::Error::other)?,
                ),
            };
            pool.install(|| pending.into_par_iter().map(prepare).collect())
        } else {
            pending.into_iter().map(prepare).collect()
        };
        for tree in trees {
            self.index.insert_prepared_tree(parent, tree)?;
        }
        Ok(())
    }

    pub(crate) fn close(
        &mut self,
        id: Id,
        kind: crate::structural::Kind,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
    ) -> io::Result<()> {
        self.flush()?;
        self.index
            .finish_container(id, kind, parent, ordinal, identity)
    }

    pub(crate) fn finish(mut self) -> io::Result<Index> {
        self.flush()?;
        Ok(self.index)
    }
}

fn node_size(node: &Node) -> usize {
    node.children.iter().fold(
        std::mem::size_of::<Node>()
            .saturating_add(node.identity.len())
            .saturating_add(node.digest.len()),
        |size, child| size.saturating_add(node_size(child)),
    )
}
