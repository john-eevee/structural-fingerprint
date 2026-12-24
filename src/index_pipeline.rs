//! Bounded batching writer over the adaptive structural index.
//!
//! Format parsers stream completed nodes here. Completed siblings of one parent
//! are buffered up to a count/byte bound, prepared into structural entries
//! serially or on a Rayon pool, and inserted into the backing index in source
//! order. Opening, closing, or querying a container flushes the current batch
//! first, so index mutations stay ordered.

use crate::cancel::{self, CancellationToken};
use crate::model::{Kind, Node, Specification};
use crate::structural_index::{Id, Index, Parent, PreparedTree};
use rayon::prelude::*;
use std::io;

const RECORDS_PER_BATCH: usize = 256;
const BYTES_PER_BATCH: usize = 1024 * 1024;

struct PendingNode {
    ordinal: usize,
    node: Node,
}

/// Pending siblings awaiting entry preparation for a single parent container.
struct Batch {
    parent: Parent,
    nodes: Vec<PendingNode>,
    bytes: usize,
}

impl Batch {
    fn new(parent: Parent) -> Self {
        Self {
            parent,
            nodes: Vec::new(),
            bytes: 0,
        }
    }
}

/// Buffers completed nodes for the shared structural index.
pub(crate) struct Pipeline {
    index: Index,
    workers: usize,
    pool: Option<rayon::ThreadPool>,
    batch: Option<Batch>,
    token: Option<CancellationToken>,
}

impl Pipeline {
    pub(crate) fn new(
        spec: Specification,
        threshold: Option<usize>,
        workers: usize,
        token: Option<&CancellationToken>,
    ) -> Self {
        let token = token.cloned();
        Self {
            index: Index::new(spec, threshold, token.clone()),
            workers,
            pool: None,
            batch: None,
            token,
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        cancel::check(self.token.as_ref())
    }

    pub(crate) fn open(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        node: Node,
    ) -> io::Result<Id> {
        self.check()?;
        self.flush()?;
        self.index.insert(parent, ordinal, node)
    }

    pub(crate) fn push(&mut self, parent: Parent, ordinal: usize, node: Node) -> io::Result<()> {
        self.check()?;
        if self
            .batch
            .as_ref()
            .is_some_and(|batch| batch.parent.id != parent.id)
        {
            self.flush()?;
        }
        let batch = self.batch.get_or_insert_with(|| Batch::new(parent));
        batch.bytes = batch.bytes.saturating_add(retained_bytes(&node));
        batch.nodes.push(PendingNode { ordinal, node });
        if batch.nodes.len() >= RECORDS_PER_BATCH || batch.bytes >= BYTES_PER_BATCH {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check()?;
        let Some(Batch { parent, nodes, .. }) = self.batch.take() else {
            return Ok(());
        };
        let spec = self.index.specification();
        let token = self.token.clone();
        let prepare = |item: PendingNode| -> io::Result<PreparedTree> {
            cancel::check(token.as_ref())?;
            PreparedTree::new(spec, parent.kind, item.ordinal, item.node, token.as_ref())
        };
        let trees: Vec<PreparedTree> = if self.workers > 1 {
            let pool = match &self.pool {
                Some(pool) => pool,
                None => self.pool.insert(
                    rayon::ThreadPoolBuilder::new()
                        .num_threads(self.workers)
                        .build()
                        .map_err(io::Error::other)?,
                ),
            };
            pool.install(|| {
                nodes
                    .into_par_iter()
                    .map(prepare)
                    .collect::<io::Result<_>>()
            })?
        } else {
            nodes.into_iter().map(prepare).collect::<io::Result<_>>()?
        };
        for tree in trees {
            self.check()?;
            self.index.insert_prepared_tree(parent, tree)?;
        }
        Ok(())
    }

    pub(crate) fn close(
        &mut self,
        id: Id,
        kind: Kind,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
    ) -> io::Result<()> {
        self.check()?;
        self.flush()?;
        self.index
            .finish_container(id, kind, parent, ordinal, identity)
    }

    pub(crate) fn digest(&mut self, id: Id) -> io::Result<Vec<u8>> {
        self.check()?;
        self.flush()?;
        Ok(self.index.node(id)?.digest)
    }

    pub(crate) fn rename_open_child(
        &mut self,
        parent: Parent,
        id: Id,
        identity: &str,
    ) -> io::Result<()> {
        self.check()?;
        self.flush()?;
        self.index.rename_open_child(parent, id, identity)
    }

    pub(crate) fn copy_subtree(
        &mut self,
        source: Id,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
    ) -> io::Result<Id> {
        self.check()?;
        self.flush()?;
        self.index.copy_subtree(source, parent, ordinal, identity)
    }

    pub(crate) fn finish(mut self) -> io::Result<Index> {
        self.check()?;
        self.flush()?;
        Ok(self.index)
    }
}

fn retained_bytes(node: &Node) -> usize {
    node.children.iter().fold(
        std::mem::size_of::<Node>()
            .saturating_add(node.identity.len())
            .saturating_add(node.digest.len()),
        |size, child| size.saturating_add(retained_bytes(child)),
    )
}
