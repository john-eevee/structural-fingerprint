//! Adaptive storage for JSON structural nodes.

use crate::hasher::DigestData;
use crate::structural::{
    Aggregate, Aggregation, Entry, Kind, Node, Specification, entry, sort_entries, unordered,
};
use rusqlite::{Connection, params};
use std::{collections::BTreeSet, io};

pub(crate) type Id = usize;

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
    fn new() -> io::Result<Self> {
        let directory = tempfile::tempdir()?;
        let connection =
            Connection::open(directory.path().join("json-index.sqlite")).map_err(database_error)?;
        connection
            .execute_batch(
                "PRAGMA cache_size = -4096;
             PRAGMA temp_store = FILE;
             CREATE TABLE nodes (
               id INTEGER PRIMARY KEY, parent INTEGER, ordinal INTEGER NOT NULL,
               identity TEXT NOT NULL, kind INTEGER NOT NULL, digest BLOB NOT NULL,
               trie_key BLOB, entry_digest BLOB,
               UNIQUE(parent, identity)
             );
             CREATE INDEX by_ordinal ON nodes(parent, ordinal);
             CREATE INDEX by_entry ON nodes(parent, entry_digest);
             CREATE INDEX by_trie ON nodes(parent, trie_key, entry_digest);
             BEGIN;",
            )
            .map_err(database_error)?;
        Ok(Self {
            connection,
            _directory: directory,
        })
    }

    fn insert(&self, id: Id, row: &Row) -> io::Result<()> {
        let (key, value) = row.entry.as_ref().map_or((None, None), |entry| {
            (Some(entry.key.as_slice()), Some(entry.value.as_slice()))
        });
        self.connection
            .prepare_cached("INSERT INTO nodes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")
            .map_err(database_error)?
            .execute(params![
                id,
                row.parent,
                row.ordinal,
                row.node.identity,
                row.node.kind as u8,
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
        self.connection
            .prepare_cached("SELECT identity, kind, digest FROM nodes WHERE id=?1")
            .map_err(database_error)?
            .query_row([id], |row| {
                let kind = match row.get::<_, u8>(1)? {
                    2 => Kind::Object,
                    3 => Kind::Array,
                    4 => Kind::String,
                    5 => Kind::Number,
                    6 => Kind::Boolean,
                    7 => Kind::Null,
                    _ => return Err(rusqlite::Error::InvalidQuery),
                };
                Ok(Node {
                    identity: row.get(0)?,
                    kind,
                    digest: row.get(2)?,
                    children: Vec::new(),
                })
            })
            .map_err(database_error)
    }

    fn children(
        &self,
        id: Id,
        kind: Kind,
        mut visit: impl FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        let sql = if kind == Kind::Object {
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

    fn aggregate(&self, spec: Specification, id: Id, kind: Kind) -> io::Result<DigestData> {
        let sql = match spec.aggregation {
            Aggregation::Merkle => {
                "SELECT trie_key, entry_digest FROM nodes WHERE parent=?1 ORDER BY trie_key, entry_digest"
            }
            Aggregation::Flat if unordered(spec, kind) => {
                "SELECT trie_key, entry_digest FROM nodes WHERE parent=?1 ORDER BY entry_digest"
            }
            Aggregation::Flat => {
                "SELECT trie_key, entry_digest FROM nodes WHERE parent=?1 ORDER BY ordinal"
            }
        };
        let mut statement = self
            .connection
            .prepare_cached(sql)
            .map_err(database_error)?;
        let mut rows = statement.query([id]).map_err(database_error)?;
        let mut aggregate = Aggregate::new(spec);
        while let Some(row) = rows.next().map_err(database_error)? {
            aggregate.push(Entry {
                key: row.get(0).map_err(database_error)?,
                value: row.get(1).map_err(database_error)?,
            });
        }
        Ok(aggregate.finish(kind))
    }

    fn finish(&self, id: Id, digest: &[u8], entry: Option<&Entry>) -> io::Result<()> {
        let (key, value) = entry.map_or((None, None), |entry| {
            (Some(entry.key.as_slice()), Some(entry.value.as_slice()))
        });
        self.connection
            .prepare_cached("UPDATE nodes SET digest=?2, trie_key=?3, entry_digest=?4 WHERE id=?1")
            .map_err(database_error)?
            .execute(params![id, digest, key, value])
            .map_err(database_error)?;
        Ok(())
    }
}

enum Storage {
    Memory(Memory),
    Disk(Disk),
}

pub(crate) struct Index {
    spec: Specification,
    threshold: Option<usize>,
    next_id: Id,
    storage: Storage,
}

impl Index {
    pub(crate) fn new(spec: Specification, threshold: Option<usize>) -> Self {
        Self {
            spec,
            threshold,
            next_id: 0,
            storage: Storage::Memory(Memory::default()),
        }
    }

    pub(crate) fn is_disk_backed(&self) -> bool {
        matches!(self.storage, Storage::Disk(_))
    }

    fn spill(&mut self) -> io::Result<()> {
        if let Storage::Memory(memory) = &self.storage {
            let disk = Disk::new()?;
            for (id, row) in memory.rows.iter().enumerate() {
                disk.insert(id, row)?;
            }
            self.storage = Storage::Disk(disk);
        }
        Ok(())
    }

    pub(crate) fn insert(
        &mut self,
        parent: Option<Id>,
        ordinal: usize,
        identity: String,
        mut node: Node,
    ) -> io::Result<Id> {
        if self
            .threshold
            .is_some_and(|threshold| self.next_id >= threshold)
        {
            self.spill()?;
        }
        if let Some(parent) = parent {
            let duplicate = match &self.storage {
                Storage::Memory(memory) => memory.identities.contains(&(parent, identity.clone())),
                Storage::Disk(disk) => disk.identity_exists(parent, &identity)?,
            };
            if duplicate {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate JSON object key",
                ));
            }
        }
        node.identity = identity;
        let id = self.next_id;
        let value = (!node.digest.is_empty() && parent.is_some())
            .then(|| entry(self.spec, None, node.identity.as_bytes(), &node.digest));
        let row = Row {
            parent,
            ordinal,
            node,
            children: Vec::new(),
            entry: value,
        };
        match &mut self.storage {
            Storage::Memory(memory) => {
                if let Some(parent) = parent {
                    memory
                        .identities
                        .insert((parent, row.node.identity.clone()));
                    memory.rows[parent].children.push(id);
                }
                memory.rows.push(row);
            }
            Storage::Disk(disk) => disk.insert(id, &row)?,
        }
        self.next_id += 1;
        Ok(id)
    }

    pub(crate) fn finish_container(
        &mut self,
        id: Id,
        kind: Kind,
        parent: Option<Id>,
        identity: &str,
    ) -> io::Result<()> {
        let digest = match &self.storage {
            Storage::Memory(memory) => {
                let mut entries = memory.rows[id]
                    .children
                    .iter()
                    .map(|&child| {
                        memory.rows[child]
                            .entry
                            .clone()
                            .ok_or_else(|| io::Error::other("unfinished JSON index child"))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                sort_entries(self.spec, kind, &mut entries);
                let mut aggregate = Aggregate::new(self.spec);
                for entry in entries {
                    aggregate.push(entry);
                }
                aggregate.finish(kind)
            }
            Storage::Disk(disk) => disk.aggregate(self.spec, id, kind)?,
        };
        let value = parent.map(|_| entry(self.spec, None, identity.as_bytes(), &digest));
        match &mut self.storage {
            Storage::Memory(memory) => {
                memory.rows[id].node.digest = digest;
                memory.rows[id].entry = value;
            }
            Storage::Disk(disk) => disk.finish(id, &digest, value.as_ref())?,
        }
        Ok(())
    }

    pub(crate) fn commit(&self) -> io::Result<()> {
        if let Storage::Disk(disk) = &self.storage {
            disk.connection
                .execute_batch("COMMIT")
                .map_err(database_error)?;
        }
        Ok(())
    }

    pub(crate) fn node(&self, id: Id) -> io::Result<Node> {
        match &self.storage {
            Storage::Memory(memory) => Ok(memory.rows[id].node.clone()),
            Storage::Disk(disk) => disk.node(id),
        }
    }

    fn children(
        &self,
        id: Id,
        kind: Kind,
        mut visit: impl FnMut(Id) -> io::Result<()>,
    ) -> io::Result<()> {
        match &self.storage {
            Storage::Memory(memory) => {
                let children = &memory.rows[id].children;
                if kind == Kind::Object {
                    let mut ordered = children.clone();
                    ordered.sort_unstable_by(|&a, &b| {
                        memory.rows[a]
                            .node
                            .identity
                            .cmp(&memory.rows[b].node.identity)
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
            Storage::Disk(disk) => disk.children(id, kind, visit),
        }
    }

    pub(crate) fn materialize(&self, id: Id) -> io::Result<Node> {
        let mut node = self.node(id)?;
        self.children(id, node.kind, |child| {
            node.children.push(self.materialize(child)?);
            Ok(())
        })?;
        Ok(node)
    }

    pub(crate) fn write_node(&self, id: Id, writer: &mut dyn io::Write) -> io::Result<()> {
        let node = self.node(id)?;
        writer.write_all(b"{\"identity\":")?;
        serde_json::to_writer(&mut *writer, &node.identity)?;
        writer.write_all(b",\"kind\":")?;
        serde_json::to_writer(&mut *writer, &node.kind)?;
        writer.write_all(b",\"digest\":")?;
        serde_json::to_writer(&mut *writer, &node.digest)?;
        writer.write_all(b",\"children\":[")?;
        let mut first = true;
        self.children(id, node.kind, |child| {
            if !first {
                writer.write_all(b",")?;
            }
            first = false;
            self.write_node(child, writer)
        })?;
        writer.write_all(b"]}")
    }
}
