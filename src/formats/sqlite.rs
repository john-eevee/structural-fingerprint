use super::{
    invalid,
    nodes::{open, optional_string, string, string_array},
};
use crate::{
    cancel::{self, CancellationToken},
    files::copy_cancellable,
    index_pipeline::Pipeline,
    structural::{Kind, Node, Specification, container, hex_digest},
    structural_index::Index,
};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use std::io::{self, Read};

pub(super) fn parse(
    mut reader: impl Read,
    spec: Specification,
    threshold: Option<usize>,
    workers: usize,
    token: Option<&CancellationToken>,
) -> io::Result<Index> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("artifact.sqlite");
    let mut file = std::fs::File::create(&path)?;
    copy_cancellable(&mut reader, &mut file, token)?;
    drop(file);
    cancel::check(token)?;
    let connection =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(invalid)?;
    connection.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA cache_size=-4096; PRAGMA temp_store=FILE;").map_err(invalid)?;
    let mut schema = connection.prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name").map_err(invalid)?;
    let mut objects = schema.query([]).map_err(invalid)?;
    let mut pipeline = Pipeline::new(spec, threshold, workers, token);
    let root = open(&mut pipeline, None, 0, "", Kind::Object)?;
    let mut ordinal = 0;
    while let Some(object) = objects.next().map_err(invalid)? {
        cancel::check(token)?;
        let kind: String = object.get(0).map_err(invalid)?;
        let name: String = object.get(1).map_err(invalid)?;
        let table: String = object.get(2).map_err(invalid)?;
        let sql: Option<String> = object.get(3).map_err(invalid)?;
        let identity = format!("{kind}:{name}");
        let node = open(&mut pipeline, Some(root), ordinal, &identity, Kind::Object)?;
        let rows = open(&mut pipeline, Some(node), 0, "rows", Kind::Multiset)?;
        if kind == "table" {
            let quoted = format!("\"{}\"", name.replace('"', "\"\""));
            let mut statement = connection
                .prepare(&format!("SELECT * FROM {quoted}"))
                .map_err(invalid)?;
            let columns = statement.column_count();
            let mut cursor = statement.query([]).map_err(invalid)?;
            let mut index = 0;
            while let Some(row) = cursor.next().map_err(invalid)? {
                cancel::check(token)?;
                let cells = (0..columns)
                    .map(|column| {
                        let value = row.get_ref(column).map_err(invalid)?;
                        cell(spec, column, value)
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                let mut row = container(spec, Kind::Array, cells);
                row.identity = hex_digest(&row.digest);
                pipeline.push(rows, index, row)?;
                index += 1;
            }
        }
        pipeline.close(rows.id, rows.kind, Some(node), 0, "rows")?;
        let sql = optional_string(spec, "sql", sql.as_deref());
        pipeline.push(node, 1, sql)?;
        pipeline.push(node, 2, string(spec, "table", &table))?;
        pipeline.close(node.id, node.kind, Some(root), ordinal, &identity)?;
        ordinal += 1;
    }
    pipeline.close(root.id, root.kind, None, 0, "")?;
    pipeline.finish()
}

fn cell(spec: Specification, column: usize, value: ValueRef<'_>) -> io::Result<Node> {
    let identity = column.to_string();
    Ok(match value {
        ValueRef::Null => string_array(spec, identity, ["null"]),
        ValueRef::Integer(value) => string_array(spec, identity, ["integer", &value.to_string()]),
        ValueRef::Real(value) => {
            string_array(spec, identity, ["real", &value.to_bits().to_string()])
        }
        ValueRef::Text(value) => string_array(
            spec,
            identity,
            ["text", std::str::from_utf8(value).map_err(invalid)?],
        ),
        ValueRef::Blob(value) => string_array(
            spec,
            identity,
            ["blob", blake3::hash(value).to_hex().as_str()],
        ),
    })
}
