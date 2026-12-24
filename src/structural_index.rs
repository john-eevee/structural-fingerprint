//! Adaptive storage for structural nodes, shared by format parsers.

use crate::aggregation::Aggregate;
use crate::cancel::{self, CancellationToken};
use crate::model::{
    Entry, Format, Kind, Manifest, Node, Specification, child_entry, fingerprint_root,
};
use rusqlite::{Connection, params};
use std::{collections::BTreeSet, io};

pub(crate) type Id = usize;

/// Default number of structural nodes retained in memory before spilling.
pub const DEFAULT_DISK_INDEX_THRESHOLD: usize = 50_000;

/// A completed artifact manifest backed by an in-memory or temporary disk index.
/// Write the manifest to preserve it after the backing index is dropped.
pub struct IndexedManifest {
    index: Index,
    specification: Specification,
    root_digest: Vec<u8>,
}

impl IndexedManifest {
    /// Specification used to generate this fingerprint.
    #[must_use]
    pub fn specification(&self) -> Specification {
        self.specification
    }

    /// The artifact root fingerprint.
    #[must_use]
    pub fn root_digest(&self) -> &[u8] {
        &self.root_digest
    }

    /// Whether the node index currently resides on disk.
    #[must_use]
    pub fn is_disk_backed(&self) -> bool {
        self.index.is_disk_backed()
    }

    /// Consume the index and return the root fingerprint.
    #[must_use]
    pub fn into_digest(self) -> Vec<u8> {
        self.root_digest
    }

    /// Materialize the complete digest tree in memory for comparison.
    ///
    /// # Errors
    /// Returns backing index read errors.
    pub fn into_manifest(self) -> io::Result<Manifest> {
        Ok(Manifest::new(
            self.specification,
            self.index.materialize(0)?,
        ))
    }

    /// Stream the standard JSON manifest without materializing its digest tree.
    ///
    /// # Errors
    /// Returns backing index or output errors.
    pub fn write(&self, mut writer: impl io::Write) -> io::Result<()> {
        self.index.check()?;
        writer.write_all(b"{\"specification\":")?;
        serde_json::to_writer(&mut writer, &self.specification)?;
        writer.write_all(b",\"root_digest\":")?;
        serde_json::to_writer(&mut writer, &self.root_digest)?;
        writer.write_all(b",\"root\":")?;
        self.index.write_node(0, &mut writer)?;
        writer.write_all(b"}")
    }
}

/// Identifies a container and its ordering/identity policy while adding children.
#[derive(Clone, Copy)]
pub(crate) struct Parent {
    pub(crate) id: Id,
    pub(crate) kind: Kind,
}

/// A node and its descendants with entry digests already computed.
///
/// `node.children` is emptied because descendants live in `children`, allowing
/// workers to prepare a subtree independently before inserting it in source order.
pub(crate) struct PreparedTree {
    ordinal: usize,
    node: Node,
    entry: Entry,
    children: Vec<PreparedTree>,
}

impl PreparedTree {
    pub(crate) fn new(
        spec: Specification,
        parent_kind: Kind,
        ordinal: usize,
        mut node: Node,
        token: Option<&CancellationToken>,
    ) -> io::Result<Self> {
        cancel::check(token)?;
        let entry = child_entry(spec, parent_kind, ordinal, &node);
        let mut children = Vec::new();
        for (index, child) in std::mem::take(&mut node.children).into_iter().enumerate() {
            cancel::check(token)?;
            children.push(Self::new(spec, node.kind, index, child, token)?);
        }
        Ok(Self {
            ordinal,
            node,
            entry,
            children,
        })
    }
}

struct Row {
    parent: Option<Id>,
    ordinal: usize,
    node: Node,
    children: Vec<Id>,
    entry: Option<Entry>,
}

#[derive(Default)]
struct Memory {
    rows: Vec<Row>,
    identities: BTreeSet<(Id, String)>,
}

struct Disk {
    connection: Connection,
    // Drop the connection before removing its private database directory.
    _directory: tempfile::TempDir,
}

fn database_error(err: rusqlite::Error) -> io::Error {
    io::Error::other(err)
}

impl Disk {
    fn new(spec: Specification) -> io::Result<Self> {
        let directory = tempfile::tempdir()?;
        let connection = Connection::open(directory.path().join("structural-index.sqlite"))
            .map_err(database_error)?;
        connection
            .execute_batch(
                "PRAGMA cache_size = -4096;
             PRAGMA temp_store = FILE;
             CREATE TABLE nodes (
               id INTEGER PRIMARY KEY, parent INTEGER, ordinal INTEGER NOT NULL,
               identity TEXT NOT NULL, kind TEXT NOT NULL, digest BLOB NOT NULL,
               trie_key BLOB, entry_digest BLOB,
               UNIQUE(parent, ordinal)
             );",
            )
            .map_err(database_error)?;
        // Maintain only the indexes needed by this artifact's ordering policy.
        if !matches!(spec.format, Format::Fasta | Format::Fastq) {
            connection
                .execute_batch("CREATE INDEX by_identity ON nodes(parent, identity);")
                .map_err(database_error)?;
        }
        connection
            .execute_batch("CREATE INDEX by_trie ON nodes(parent, trie_key, entry_digest);")
            .map_err(database_error)?;
        connection.execute_batch("BEGIN;").map_err(database_error)?;
        Ok(Self {
            connection,
            _directory: directory,
        })
    }

    fn insert(&self, id: Id, row: &Row) -> io::Result<()> {
        let (key, value) = row.entry.as_ref().map_or((None, None), |entry| {
            (
                Some(entry.routing_key.as_slice()),
                Some(entry.entry_digest.as_slice()),
            )
        });
        self.connection
            .prepare_cached("INSERT INTO nodes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")
            .map_err(database_error)?
            .execute(params![
                id,
                row.parent,
                row.ordinal,
                row.node.identity,
                serde_json::to_string(&row.node.kind)?,
                row.node.digest,
                key,
                value
            ])
            .map_err(database_error)?;
        Ok(())
    }

    fn identity_exists(&self, parent: Id, identity: &str) -> io::Result<bool> {
        self.connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM nodes WHERE parent=?1 AND identity=?2)")
            .map_err(database_error)?
            .query_row(params![parent, identity], |row| row.get(0))
            .map_err(database_error)
    }

    fn node(&self, id: Id) -> io::Result<Node> {
        let (identity, kind, digest): (String, String, Vec<u8>) = self
            .connection
            .prepare_cached("SELECT identity, kind, digest FROM nodes WHERE id=?1")
            .map_err(database_error)?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(database_error)?;
        Ok(Node {
            identity,
            kind: serde_json::from_str(&kind)?,
            digest,
            children: Vec::new(),
        })
    }

    fn children(
        &self,
        id: Id,
        kind: Kind,
        mut visit: impl FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        let sql = if kind.canonical_child_order() {
            "SELECT id FROM nodes WHERE parent=?1 ORDER BY identity"
        } else {
            "SELECT id FROM nodes WHERE parent=?1 ORDER BY ordinal"
        };
        let mut statement = self
            .connection
            .prepare_cached(sql)
            .map_err(database_error)?;
        let mut rows = statement.query([id]).map_err(database_error)?;
        while let Some(row) = rows.next().map_err(database_error)? {
            visit(row.get(0).map_err(database_error)?)?;
        }
        Ok(())
    }

    // Read child payloads alongside their IDs for streaming output. This avoids
    // a separate primary-key lookup for every node in the manifest.
    fn child_nodes(
        &self,
        id: Id,
        kind: Kind,
        mut visit: impl FnMut(Id, Node) -> io::Result<()>,
    ) -> io::Result<()> {
        let sql = if kind.canonical_child_order() {
            "SELECT id, identity, kind, digest FROM nodes WHERE parent=?1 ORDER BY identity"
        } else {
            "SELECT id, identity, kind, digest FROM nodes WHERE parent=?1 ORDER BY ordinal"
        };
        let mut statement = self
            .connection
            .prepare_cached(sql)
            .map_err(database_error)?;
        let mut rows = statement.query([id]).map_err(database_error)?;
        while let Some(row) = rows.next().map_err(database_error)? {
            let kind: String = row.get(2).map_err(database_error)?;
            let node = Node {
                identity: row.get(1).map_err(database_error)?,
                kind: serde_json::from_str(&kind)?,
                digest: row.get(3).map_err(database_error)?,
                children: Vec::new(),
            };
            visit(row.get(0).map_err(database_error)?, node)?;
        }
        Ok(())
    }

    fn entries(&self, id: Id, visit: &mut dyn FnMut(Entry) -> io::Result<()>) -> io::Result<()> {
        let mut statement = self
            .connection
            .prepare_cached(
                "SELECT trie_key, entry_digest FROM nodes WHERE parent=?1 ORDER BY trie_key, entry_digest",
            )
            .map_err(database_error)?;
        let mut rows = statement.query([id]).map_err(database_error)?;
        while let Some(row) = rows.next().map_err(database_error)? {
            visit(Entry {
                routing_key: row.get(0).map_err(database_error)?,
                entry_digest: row.get(1).map_err(database_error)?,
            })?;
        }
        Ok(())
    }

    fn finish(&self, id: Id, digest: &[u8], entry: Option<&Entry>) -> io::Result<()> {
        let (key, value) = entry.map_or((None, None), |entry| {
            (
                Some(entry.routing_key.as_slice()),
                Some(entry.entry_digest.as_slice()),
            )
        });
        self.connection
            .prepare_cached("UPDATE nodes SET digest=?2, trie_key=?3, entry_digest=?4 WHERE id=?1")
            .map_err(database_error)?
            .execute(params![id, digest, key, value])
            .map_err(database_error)?;
        Ok(())
    }
}

// Storage operations preserve source ordinals and expose ordered child scans.
// The index owns fingerprint semantics and chooses when to migrate.
trait IndexStorage: Send {
    fn is_disk(&self) -> bool;
    fn spill(&self, spec: Specification) -> io::Result<Box<dyn IndexStorage>>;
    fn insert_row(&mut self, id: Id, parent: Option<Parent>, row: Row) -> io::Result<()>;
    fn identity_exists(&self, parent: Id, identity: &str) -> io::Result<bool>;
    fn node(&self, id: Id) -> io::Result<Node>;
    fn child_at(&self, parent: Id, ordinal: usize) -> io::Result<Option<Id>>;
    fn rename(&mut self, parent: Id, id: Id, identity: &str) -> io::Result<()>;
    fn children(
        &self,
        id: Id,
        kind: Kind,
        visit: &mut dyn FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()>;
    fn child_nodes(
        &self,
        id: Id,
        kind: Kind,
        visit: &mut dyn FnMut(Id, Node) -> io::Result<()>,
    ) -> io::Result<()> {
        self.children(id, kind, &mut |child| visit(child, self.node(child)?))
    }
    fn entries(&self, id: Id, visit: &mut dyn FnMut(Entry) -> io::Result<()>) -> io::Result<()>;
    fn finish(&mut self, id: Id, digest: Vec<u8>, entry: Option<Entry>) -> io::Result<()>;
    fn commit(&self) -> io::Result<()> {
        Ok(())
    }
}

impl IndexStorage for Memory {
    fn is_disk(&self) -> bool {
        false
    }
    fn spill(&self, spec: Specification) -> io::Result<Box<dyn IndexStorage>> {
        let disk = Disk::new(spec)?;
        for (id, row) in self.rows.iter().enumerate() {
            disk.insert(id, row)?;
        }
        Ok(Box::new(disk))
    }
    fn insert_row(&mut self, id: Id, parent: Option<Parent>, row: Row) -> io::Result<()> {
        if let Some(parent) = parent {
            if parent.kind.unique_child_identities() {
                self.identities
                    .insert((parent.id, row.node.identity.clone()));
            }
            self.rows[parent.id].children.push(id);
        }
        self.rows.push(row);
        Ok(())
    }
    fn identity_exists(&self, parent: Id, identity: &str) -> io::Result<bool> {
        Ok(self.identities.contains(&(parent, identity.to_owned())))
    }
    fn node(&self, id: Id) -> io::Result<Node> {
        Ok(self.rows[id].node.clone())
    }
    fn child_at(&self, parent: Id, ordinal: usize) -> io::Result<Option<Id>> {
        Ok(self.rows[parent].children.get(ordinal).copied())
    }
    fn rename(&mut self, parent: Id, id: Id, identity: &str) -> io::Result<()> {
        let row = &mut self.rows[id];
        self.identities.remove(&(parent, row.node.identity.clone()));
        self.identities.insert((parent, identity.to_owned()));
        identity.clone_into(&mut row.node.identity);
        Ok(())
    }
    fn children(
        &self,
        id: Id,
        kind: Kind,
        visit: &mut dyn FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        let children = &self.rows[id].children;
        if kind.canonical_child_order() {
            let mut ordered = children.clone();
            ordered.sort_unstable_by(|&a, &b| {
                self.rows[a].node.identity.cmp(&self.rows[b].node.identity)
            });
            for child in ordered {
                visit(child)?;
            }
        } else {
            for &child in children {
                visit(child)?;
            }
        }
        Ok(())
    }
    fn entries(&self, id: Id, visit: &mut dyn FnMut(Entry) -> io::Result<()>) -> io::Result<()> {
        let mut entries = self.rows[id]
            .children
            .iter()
            .map(|&child| {
                self.rows[child]
                    .entry
                    .clone()
                    .ok_or_else(|| io::Error::other("unfinished structural index child"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort_unstable();
        for entry in entries {
            visit(entry)?;
        }
        Ok(())
    }
    fn finish(&mut self, id: Id, digest: Vec<u8>, entry: Option<Entry>) -> io::Result<()> {
        self.rows[id].node.digest = digest;
        self.rows[id].entry = entry;
        Ok(())
    }
}

impl IndexStorage for Disk {
    fn is_disk(&self) -> bool {
        true
    }
    fn spill(&self, _spec: Specification) -> io::Result<Box<dyn IndexStorage>> {
        Err(io::Error::other("index is already disk backed"))
    }
    fn insert_row(&mut self, id: Id, _parent: Option<Parent>, row: Row) -> io::Result<()> {
        self.insert(id, &row)
    }
    fn identity_exists(&self, parent: Id, identity: &str) -> io::Result<bool> {
        Disk::identity_exists(self, parent, identity)
    }
    fn node(&self, id: Id) -> io::Result<Node> {
        Disk::node(self, id)
    }
    fn child_at(&self, parent: Id, ordinal: usize) -> io::Result<Option<Id>> {
        use rusqlite::OptionalExtension as _;
        self.connection
            .prepare_cached("SELECT id FROM nodes WHERE parent=?1 AND ordinal=?2")
            .map_err(database_error)?
            .query_row(params![parent, ordinal], |row| row.get(0))
            .optional()
            .map_err(database_error)
    }
    fn rename(&mut self, _parent: Id, id: Id, identity: &str) -> io::Result<()> {
        self.connection
            .prepare_cached("UPDATE nodes SET identity=?2 WHERE id=?1")
            .map_err(database_error)?
            .execute(params![id, identity])
            .map_err(database_error)?;
        Ok(())
    }
    fn children(
        &self,
        id: Id,
        kind: Kind,
        visit: &mut dyn FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        Disk::children(self, id, kind, visit)
    }
    fn child_nodes(
        &self,
        id: Id,
        kind: Kind,
        visit: &mut dyn FnMut(Id, Node) -> io::Result<()>,
    ) -> io::Result<()> {
        Disk::child_nodes(self, id, kind, visit)
    }
    fn entries(&self, id: Id, visit: &mut dyn FnMut(Entry) -> io::Result<()>) -> io::Result<()> {
        Disk::entries(self, id, visit)
    }
    fn finish(&mut self, id: Id, digest: Vec<u8>, entry: Option<Entry>) -> io::Result<()> {
        Disk::finish(self, id, &digest, entry.as_ref())
    }
    fn commit(&self) -> io::Result<()> {
        self.connection
            .execute_batch("COMMIT")
            .map_err(database_error)
    }
}

pub(crate) struct Index {
    spec: Specification,
    threshold: Option<usize>,
    next_id: Id,
    storage: Box<dyn IndexStorage>,
    token: Option<CancellationToken>,
}

impl Index {
    pub(crate) fn new(
        spec: Specification,
        threshold: Option<usize>,
        token: Option<CancellationToken>,
    ) -> Self {
        Self {
            spec,
            threshold,
            next_id: 0,
            storage: Box::new(Memory::default()),
            token,
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        cancel::check(self.token.as_ref())
    }

    pub(crate) fn is_disk_backed(&self) -> bool {
        self.storage.is_disk()
    }

    pub(crate) fn specification(&self) -> Specification {
        self.spec
    }

    fn spill(&mut self) -> io::Result<()> {
        if !self.storage.is_disk() {
            self.storage = self.storage.spill(self.spec)?;
        }
        Ok(())
    }

    /// Insert a shallow node. Children must arrive in consecutive ordinal order.
    /// Complete subtrees are inserted through `insert_prepared_tree`.
    pub(crate) fn insert(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        node: Node,
    ) -> io::Result<Id> {
        self.check()?;
        let value = parent
            .filter(|_| !node.digest.is_empty())
            .map(|parent| child_entry(self.spec, parent.kind, ordinal, &node));
        self.insert_with_entry(parent, ordinal, node, value)
    }

    fn insert_with_entry(
        &mut self,
        parent: Option<Parent>,
        ordinal: usize,
        node: Node,
        value: Option<Entry>,
    ) -> io::Result<Id> {
        self.check()?;
        if !node.children.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insert complete structural trees with insert_prepared_tree",
            ));
        }
        if self
            .threshold
            .is_some_and(|threshold| self.next_id >= threshold)
        {
            self.spill()?;
        }
        if let Some(parent) = parent.filter(|parent| parent.kind.unique_child_identities()) {
            let duplicate = self.storage.identity_exists(parent.id, &node.identity)?;
            if duplicate {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate JSON object key",
                ));
            }
        }
        let id = self.next_id;
        let row = Row {
            parent: parent.map(|parent| parent.id),
            ordinal,
            node,
            children: Vec::new(),
            entry: value,
        };
        self.storage.insert_row(id, parent, row)?;
        self.next_id += 1;
        Ok(id)
    }

    /// Insert a tree prepared by a worker without recalculating entry hashes.
    pub(crate) fn insert_prepared_tree(
        &mut self,
        parent: Parent,
        tree: PreparedTree,
    ) -> io::Result<()> {
        let kind = tree.node.kind;
        let id = self.insert_with_entry(Some(parent), tree.ordinal, tree.node, Some(tree.entry))?;
        for child in tree.children {
            self.insert_prepared_tree(Parent { id, kind }, child)?;
        }
        Ok(())
    }

    pub(crate) fn finish_container(
        &mut self,
        id: Id,
        kind: Kind,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
    ) -> io::Result<()> {
        self.check()?;
        let mut aggregate = Aggregate::new();
        self.storage.entries(id, &mut |entry| {
            aggregate.push(entry);
            Ok(())
        })?;
        let digest = aggregate.finish(kind);
        let value = parent.map(|parent| {
            let node = Node {
                identity: identity.to_owned(),
                kind,
                digest: digest.clone(),
                children: Vec::new(),
            };
            child_entry(self.spec, parent.kind, ordinal, &node)
        });
        self.storage.finish(id, digest, value)?;
        Ok(())
    }

    // YAML collection keys are parsed before their canonical identities are known.
    pub(crate) fn rename_open_child(
        &mut self,
        parent: Parent,
        id: Id,
        identity: &str,
    ) -> io::Result<()> {
        self.check()?;
        if !parent.kind.unique_child_identities() || !self.node(id)?.digest.is_empty() {
            return Err(io::Error::other(
                "rename requires an unfinished object child",
            ));
        }
        if self.storage.identity_exists(parent.id, identity)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate mapping key",
            ));
        }
        self.storage.rename(parent.id, id, identity)
    }

    // Copy an already closed YAML anchor without materializing its descendants.
    // YAML containers are inserted in contiguous source-ordinal order.
    pub(crate) fn copy_subtree(
        &mut self,
        source: Id,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
    ) -> io::Result<Id> {
        self.copy_subtree_at_depth(source, parent, ordinal, identity, 0)
    }

    fn copy_subtree_at_depth(
        &mut self,
        source: Id,
        parent: Option<Parent>,
        ordinal: usize,
        identity: &str,
        depth: usize,
    ) -> io::Result<Id> {
        self.check()?;
        if depth > 512 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expanded YAML anchor nesting limit exceeded",
            ));
        }
        let mut node = self.node(source)?;
        if node.digest.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cyclic or unfinished YAML anchor",
            ));
        }
        identity.clone_into(&mut node.identity);
        let kind = node.kind;
        let target = self.insert(parent, ordinal, node)?;
        let mut ordinal = 0;
        while let Some(child) = self.storage.child_at(source, ordinal)? {
            let identity = self.node(child)?.identity;
            self.copy_subtree_at_depth(
                child,
                Some(Parent { id: target, kind }),
                ordinal,
                &identity,
                depth + 1,
            )?;
            ordinal += 1;
        }
        Ok(target)
    }

    pub(crate) fn complete(self) -> io::Result<IndexedManifest> {
        self.check()?;
        self.storage.commit()?;
        self.check()?;
        let specification = self.spec;
        let root = self.node(0)?;
        if root.digest.is_empty() {
            return Err(io::Error::other("unfinished structural index root"));
        }
        let root_digest = fingerprint_root(specification, &root);
        Ok(IndexedManifest {
            index: self,
            specification,
            root_digest,
        })
    }

    pub(crate) fn node(&self, id: Id) -> io::Result<Node> {
        self.storage.node(id)
    }

    fn children(
        &self,
        id: Id,
        kind: Kind,
        mut visit: impl FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        self.storage.children(id, kind, &mut visit)
    }

    pub(crate) fn materialize(&self, id: Id) -> io::Result<Node> {
        self.check()?;
        let mut node = self.node(id)?;
        self.children(id, node.kind, |child| {
            node.children.push(self.materialize(child)?);
            Ok(())
        })?;
        Ok(node)
    }

    pub(crate) fn write_node(&self, id: Id, writer: &mut dyn io::Write) -> io::Result<()> {
        self.check()?;
        self.write_node_data(id, &self.node(id)?, writer)
    }

    fn write_node_data(&self, id: Id, node: &Node, writer: &mut dyn io::Write) -> io::Result<()> {
        self.check()?;
        writer.write_all(b"{\"identity\":")?;
        serde_json::to_writer(&mut *writer, &node.identity)?;
        writer.write_all(b",\"kind\":")?;
        serde_json::to_writer(&mut *writer, &node.kind)?;
        writer.write_all(b",\"digest\":")?;
        serde_json::to_writer(&mut *writer, &node.digest)?;
        writer.write_all(b",\"children\":[")?;
        let mut first = true;
        let mut write_child = |child, node| {
            if !first {
                writer.write_all(b",")?;
            }
            first = false;
            self.write_node_data(child, &node, writer)
        };
        if node.kind.container() {
            self.storage.child_nodes(id, node.kind, &mut write_child)?;
        }
        writer.write_all(b"]}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mode;

    #[test]
    fn disk_indexes_follow_the_ordering_policy() {
        for (format, mode, expected) in [
            (Format::Fasta, Mode::SequenceMultiset, vec!["by_trie"]),
            (
                Format::Json,
                Mode::Structural,
                vec!["by_identity", "by_trie"],
            ),
            (Format::Fastq, Mode::Structural, vec!["by_trie"]),
            (Format::Fastq, Mode::ReadMultiset, vec!["by_trie"]),
        ] {
            let disk = Disk::new(Specification::new(format, mode)).unwrap();
            let mut statement = disk.connection.prepare(
                "SELECT name FROM sqlite_master WHERE type='index' AND name LIKE 'by_%' ORDER BY name"
            ).unwrap();
            let names = statement
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(names, expected);
        }
    }
}
